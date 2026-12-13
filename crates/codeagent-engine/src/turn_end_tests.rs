//! The final callback is a synchronous handoff to an independent caller.
//! Waiting or backing off here would hide a race in the engine.
use super::*;
use axum::{Router, routing::post};
use std::{fs, net::Ipv4Addr};

async fn respond() -> ([(&'static str, &'static str); 1], String) {
    let response =
        json!({"id":"res-local", "usage":{"input_tokens":2,"output_tokens":1,"total_tokens":3}});
    let chunks = [
        json!({"type":"response.created","response":{"id":"res-local"}}),
        json!({"type":"response.output_item.done","item":{"type":"message","role":"assistant","id":"msg-local","content":[{"type":"output_text","text":"done"}]}}),
        json!({"type":"response.completed","response":response}),
    ];
    let body = chunks
        .iter()
        .map(|v| format!("event: {}\ndata: {v}\n\n", v["type"].as_str().unwrap()))
        .collect();
    ([("content-type", "text/event-stream")], body)
}

async fn handoff() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("state");
    let project = tmp.path().join("project");
    fs::create_dir(&home)?;
    fs::create_dir(&project)?;
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let addr = listener.local_addr()?;
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            Router::new().route("/v1/responses", post(respond)),
        )
        .await
    });
    fs::write(
        home.join("config.toml"),
        format!(
            r#"
[provider]
model="gpt-5.1-codex"
base_url="http://{addr}/v1"
[tools]
execution="workspace_write"
approval="strict"
[sandbox]
required=false
network=true
[features]
patch=true
"#
        ),
    )?;
    let c = ResolvedConfig::load(Some(&home), &project, None)?;
    let mut completions = 0;
    let engine = prepare_engine_home(&c.home)?;
    let mut prior = None;
    for _ in 0..2 {
        let session = prior
            .clone()
            .map(sessions::SessionAction::Resume)
            .unwrap_or_default();
        let result = CodexEngineAdapter
            .run(
                RunRequest {
                    config: c.clone(),
                    prompt: "Reply with done.".into(),
                    timeout: Duration::from_secs(45),
                    options: RunOptions {
                        session,
                        ..RunOptions::default()
                    },
                },
                &mut |event| {
                    if event.kind == "run.completed" {
                        completions += 1;
                        let id = event.thread_id.context("missing final thread ID")?;
                        let _session = sessions::lock(&engine, ThreadId::from_string(&id)?)?;
                        let _write = local_state::writing(&c)?;
                        let current = ledger::replay(&c, &id, 0, 512)?;
                        assert_eq!(
                            current["events"].as_array().unwrap().last().unwrap()["kind"],
                            "run.completed"
                        );
                    }
                    Ok(())
                },
            )
            .await?;
        assert!(
            matches!(result.status, RunStatus::Completed),
            "{:?}",
            result.error
        );
        assert_eq!(result.message.as_deref(), Some("done"));
        if prior.is_some() {
            assert_eq!(result.thread_id, prior);
        }
        prior = result.thread_id;
    }
    server.abort();
    assert_eq!(completions, 2);
    Ok(())
}

#[test]
fn completed_observer_can_start_same_session_and_checkout_immediately() {
    std::thread::Builder::new()
        .stack_size(12 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_stack_size(8 << 20)
                .enable_all()
                .build()?
                .block_on(handoff())
        })
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
}
