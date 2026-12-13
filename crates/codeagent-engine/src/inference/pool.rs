//! One optional, short-lived adapter per workbench. Launch with a cleared
//! environment, private pipes and no project directory as its working folder.
//! Never retry a failed exchange. Cancellation drops the owned process tree.
use super::*;
use crate::executions::{Child, Spec, Tree};
use std::{
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Mutex,
};

#[derive(Clone, Default)]
pub(crate) struct Pool(Arc<Mutex<Option<Worker>>>);

struct Worker {
    revision: String,
    authority: String,
    last_used: Instant,
    tree: Tree,
    child: Child,
    _folder: tempfile::TempDir,
    stderr: tokio::task::JoinHandle<()>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tree.stop();
        self.stderr.abort();
    }
}

impl Worker {
    fn start(c: &ResolvedConfig, model: &Model, revision: &str) -> Result<Self> {
        let authority = crate::permissions::fingerprint(c)?;
        let folder = tempfile::tempdir()?;
        let adapter = program(model, &folder)?;
        let mut args = adapter.args;
        args.insert(3, "--frames".to_owned());
        let spec = Spec {
            program: adapter.command.to_string_lossy().into_owned(),
            args,
            timeout_secs: 180,
            input: Some(String::new()),
        };
        let (tree, mut child) = Tree::start(c, folder.path(), &spec)?;
        let mut errors = child
            .stderr
            .take()
            .context("missing adapter error stream")?;
        // Warnings and interpreter diagnostics may contain application input.
        // Drain without retaining or forwarding them to another client.
        let stderr = tokio::spawn(async move {
            let _ = tokio::io::copy(&mut errors, &mut tokio::io::sink()).await;
        });
        Ok(Self {
            revision: revision.into(),
            authority,
            last_used: Instant::now(),
            tree,
            child,
            _folder: folder,
            stderr,
        })
    }

    async fn exchange(&mut self, input: &[u8]) -> Result<Value> {
        let writer = self.child.stdin.as_mut().context("missing adapter input")?;
        let reader = self
            .child
            .stdout
            .as_mut()
            .context("missing adapter output")?;
        ensure!(input.len() <= 25 << 20, "adapter input limit");
        writer.write_u32_le(input.len().try_into()?).await?;
        writer.write_all(input).await?;
        writer.flush().await?;
        let n = reader.read_u32_le().await? as usize;
        ensure!(
            (1..=LIMIT).contains(&n),
            "invalid local model response size"
        );
        let mut raw = vec![0; n];
        reader.read_exact(&mut raw).await?;
        let mut reply: Value = serde_json::from_slice(&raw)?;
        ensure!(
            reply["version"] == 1 && reply["result"].is_object(),
            "local_inference_failed: check the input, local dependencies and model files"
        );
        Ok(reply["result"].take())
    }

    async fn stop(mut self) -> Result<()> {
        self.tree.stop()?;
        tokio::time::timeout(Duration::from_secs(5), self.child.wait())
            .await
            .context("local_model_shutdown_unconfirmed")??;
        Ok(())
    }
}

async fn expire(weak: Weak<Mutex<Option<Worker>>>, when: Instant, ttl: Duration) {
    tokio::time::sleep(ttl).await;
    let Some(lock) = weak.upgrade() else { return };
    let mut slot = lock.lock().await;
    if slot
        .as_ref()
        .is_some_and(|w| w.last_used == when && w.last_used.elapsed() >= ttl)
        && let Some(worker) = slot.take()
    {
        let _ = worker.stop().await;
    }
}

impl Pool {
    pub(crate) async fn check_config(&self, c: &ResolvedConfig) -> Result<()> {
        let Ok(mut slot) = self.0.try_lock() else {
            return Ok(());
        };
        if let Some(worker) = slot.as_ref()
            && (integrations::host(c).is_err()
                || crate::permissions::fingerprint(c)? != worker.authority)
            && let Some(old) = slot.take()
        {
            old.stop().await?;
        }
        Ok(())
    }

    pub(crate) async fn release(&self) -> Result<Value> {
        let mut slot = self.0.lock().await;
        let released = slot.take();
        let changed = released.is_some();
        if let Some(worker) = released {
            worker.stop().await?;
        }
        Ok(json!({"released":changed}))
    }

    pub(super) async fn infer(
        &self,
        c: &ResolvedConfig,
        model: &Model,
        revision: &str,
        args: Value,
    ) -> Result<Value> {
        let mut slot = self
            .0
            .try_lock()
            .context("local_model_busy: finish the previous request first")?;
        let mut worker = slot.take();
        let authority = crate::permissions::fingerprint(c)?;
        if worker.as_ref().is_some_and(|w| {
            w.revision != revision
                || w.authority != authority
                || w.last_used.elapsed() >= Duration::from_secs(model.keep_alive_secs)
        }) && let Some(stale) = worker.take()
        {
            stale.stop().await?;
        }
        let reused = worker.is_some();
        // Keep worker ownership in this future until the entire frame was checked.
        // Any error or cancellation discards the process and both private pipes.
        let mut worker = match worker {
            Some(w) => w,
            None => Worker::start(c, model, revision)?,
        };
        let input = serde_json::to_vec(&args)?;
        let mut result = tokio::time::timeout(Duration::from_secs(180), worker.exchange(&input))
            .await
            .context("local_inference_timeout")?
            .context("local_inference_failed: worker stopped, no automatic retry")?;
        crate::permissions::revalidate(c, &worker.authority)?;
        let ttl = Duration::from_secs(model.keep_alive_secs);
        result["reused"] = json!(reused);
        result["keep_alive_secs"] = json!(model.keep_alive_secs);
        worker.last_used = Instant::now();
        let when = worker.last_used;
        *slot = Some(worker);
        tokio::spawn(expire(Arc::downgrade(&self.0), when, ttl));
        Ok(result)
    }
}
