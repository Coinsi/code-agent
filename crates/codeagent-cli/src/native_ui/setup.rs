//! Foreground-only local launcher. No executable or model path is ever
//! automatically populated from project settings, PATH or recent files.
//! Restoring a remembered model requires an explicit click plus confirmation.
use super::*;
use codeagent_engine::local_model::{Options, Service, Shortcut};
use codeagent_engine::workbench::Workbench;
use std::path::Path;
use tokio::runtime::Handle;

#[cfg(windows)]
mod picker;

pub(super) struct WindowServices {
    pub runtime: Handle,
    pub current: Workbench,
    pub web: Option<crate::ui::DesktopBridge>,
    pub owner: Option<crate::LocalOwner>,
}

impl WindowServices {
    pub(super) fn bridge(&mut self) -> Result<&crate::ui::DesktopBridge> {
        if !self.online() {
            self.disconnect()?;
            self.web = Some(
                self.runtime
                    .block_on(crate::ui::DesktopBridge::listen(self.current.clone()))?,
            );
        }
        self.web.as_ref().context("网页工作台未启动")
    }
    pub(super) fn online(&self) -> bool {
        self.web.as_ref().is_some_and(|b| b.online())
    }
    pub(super) fn disconnect(&mut self) -> Result<()> {
        if let Some(web) = self.web.take() {
            self.runtime.block_on(web.stop())?;
        }
        Ok(())
    }
    pub(super) fn close(&mut self) -> Result<()> {
        let browser = self.disconnect();
        self.runtime.block_on(self.current.shutdown());
        if let Some(owner) = self.owner.take() {
            self.runtime.block_on(owner.shutdown())?;
        }
        browser
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Folder,
    Runner,
    Weights,
    Vision,
}
impl Field {
    fn title(self) -> &'static str {
        match self {
            Self::Folder => "项目文件夹",
            Self::Runner => "运行程序",
            Self::Weights => "模型文件",
            Self::Vision => "视觉投影文件",
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Self::Folder => "要打开的项目目录",
            Self::Runner if cfg!(windows) => "选择可信的 llama-server.exe",
            Self::Runner => "本机 llama-server 的绝对路径",
            Self::Weights => "选择一个 .gguf 文件",
            Self::Vision => "与模型匹配的 mmproj .gguf 文件",
        }
    }
}

#[derive(Default)]
struct FormData {
    folder: String,
    runner: String,
    weights: String,
    vision: String,
    images: bool,
    device: String,
    context: String,
    reasoning_budget: u32,
    edit: bool,
}
impl FormData {
    fn field(&mut self, key: Field) -> &mut String {
        match key {
            Field::Folder => &mut self.folder,
            Field::Runner => &mut self.runner,
            Field::Weights => &mut self.weights,
            Field::Vision => &mut self.vision,
        }
    }

    fn assign(&mut self, key: Field, path: PathBuf) -> Result<()> {
        *self.field(key) = path
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("路径含有无法显示的字符"))?;
        if key == Field::Vision {
            self.images = true
        }
        Ok(())
    }

    fn drop_path(&mut self, path: PathBuf) -> Result<()> {
        let field = if path.is_dir() {
            Field::Folder
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
        {
            if path
                .file_name()
                .is_some_and(|s| s.to_string_lossy().to_ascii_lowercase().contains("mmproj"))
            {
                Field::Vision
            } else {
                Field::Weights
            }
        } else if path
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(executable()))
        {
            Field::Runner
        } else {
            anyhow::bail!("请拖入项目目录、{} 或 GGUF 文件", executable())
        };
        self.assign(field, path)
    }

    fn validate(&self) -> Result<Selection> {
        let directory = selected(&self.folder, Field::Folder)?;
        let server = selected(&self.runner, Field::Runner)?;
        let model = selected(&self.weights, Field::Weights)?;
        let projector = self
            .images
            .then(|| selected(&self.vision, Field::Vision))
            .transpose()?;
        ensure!(
            projector.as_ref() != Some(&model),
            "模型和视觉投影文件应分别选择"
        );
        let context = self
            .context
            .trim()
            .parse::<i64>()
            .context("上下文窗口应是整数")?;
        ensure!(
            (4096..=131072).contains(&context),
            "上下文窗口应在 4096 至 131072 之间"
        );
        let device = self.device.trim();
        ensure!(
            !device.is_empty()
                && device.len() <= 64
                && device.as_bytes()[0].is_ascii_alphanumeric()
                && device
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-:.".contains(&b)),
            "请填写设备名，例如 auto 或 Vulkan1"
        );
        Ok(Selection {
            directory,
            options: Options {
                server,
                model,
                projector,
                device: device.to_owned(),
                context,
                reasoning_budget: self.reasoning_budget,
                edit: self.edit,
            },
        })
    }
}
fn executable() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

fn selected(input: &str, key: Field) -> Result<PathBuf> {
    let input = input.trim();
    let path = Path::new(
        input
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(input),
    );
    let label = key.title();
    ensure!(path.is_absolute(), "{}需要完整路径", label);
    // The launch card must display the same canonical location that the
    // service opens. Never interpret shell variables or execute a command.
    let canonical =
        std::fs::canonicalize(path).with_context(|| format!("无法访问{label}，请检查路径"))?;
    let shown = canonical.to_str().context("路径含有无法显示的字符")?;
    ensure!(
        !shown.chars().any(
            |c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        ),
        "请改用不含控制字符的路径"
    );
    if key == Field::Folder {
        ensure!(canonical.is_dir(), "项目路径不是文件夹");
    } else {
        ensure!(canonical.is_file(), "{}需要文件路径", label);
        if key == Field::Runner {
            ensure!(
                canonical
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(executable())),
                "请选择可信的 {}",
                executable()
            );
        } else {
            ensure!(
                canonical
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf")),
                "{}必须是 GGUF 格式",
                label
            );
        }
    }
    Ok(canonical)
}

struct Selection {
    directory: PathBuf,
    options: Options,
}
struct Loading {
    started: Instant,
    task: tokio::task::JoinHandle<Result<(Service, ResolvedConfig)>>,
}

#[derive(Default)]
pub(super) struct Launcher {
    pub open: bool,
    fields: FormData,
    saved: Option<Shortcut>,
    remember: bool,
    using_saved: bool,
    check: Option<Selection>,
    pending: Option<Loading>,
    error: String,
    #[cfg(windows)]
    picker: Option<(Field, std::sync::mpsc::Receiver<Result<Option<PathBuf>>>)>,
}
impl Drop for Launcher {
    fn drop(&mut self) {
        if let Some(p) = self.pending.take() {
            p.task.abort()
        }
    }
}

impl Launcher {
    pub fn start_screen(&mut self, client: &Client) {
        if self.fields.context.is_empty() {
            self.fields = FormData {
                folder: val(&client.config["workspace"]).to_owned(),
                device: "auto".into(),
                context: "16384".into(),
                ..Default::default()
            };
        }
        self.error.clear();
        self.check = None;
        self.open = true;
        if self.using_saved {
            self.clear_saved_selection();
        }
        self.remember = false;
        self.saved = None;
        match client.app.config().and_then(|c| Shortcut::load(&c)) {
            Ok(value) => self.saved = value,
            Err(e) => self.error = format!("无法读取本机模型记录，仍可手动选择。{e}"),
        }
    }

    fn validate_window(client: &Client) -> Result<()> {
        ensure!(
            client.config["local_model"].is_null(),
            "当前已启动本机服务，请重新打开桌面再切换模型"
        );
        ensure!(
            client.config["profile"].is_null(),
            "使用自定义配置时请在新窗口启动本机模型"
        );
        ensure!(
            !client.unsent(),
            "请先处理草稿和未发送的附件，或打开新的桌面窗口"
        );
        ensure!(
            client.terminal.is_null() || client.terminal["finished"] == true,
            "请先停止终端或打开新的桌面窗口"
        );
        let tasks = client.api("run.list", json!({}))?;
        ensure!(
            tasks.as_array().is_some_and(|items| items.iter().all(|r| {
                !matches!(val(&r["status"]), "running" | "waiting" | "stopping")
                    && r["queue_length"].as_u64().unwrap_or(0) == 0
            })),
            "请先完成后台会话并取回暂停的排队内容，或打开新的桌面窗口"
        );
        Ok(())
    }

    fn begin(&mut self, services: &WindowServices, client: &Client) -> Result<()> {
        ensure!(
            !services.online(),
            "请先在桌面侧栏断开网页工作台，或打开新的桌面窗口"
        );
        Self::validate_window(client)?;
        let home = client.app.config()?.home;
        let selection = self.check.take().context("请先检查启动选项")?;
        ensure!(
            self.pending.is_none() && services.owner.is_none(),
            "本机服务已启动"
        );
        let pin = self
            .saved
            .clone()
            .filter(|s| s.matches(&selection.options) || self.using_saved);
        self.pending = Some(Loading {
            started: Instant::now(),
            task: services.runtime.spawn(async move {
                Service::start_confirmed(
                    selection.options,
                    Some(&home),
                    &selection.directory,
                    pin.as_ref(),
                )
                .await
            }),
        });
        Ok(())
    }

    fn finish(&mut self, services: &mut WindowServices, client: &mut Client) -> Result<()> {
        if !self.pending.as_ref().is_some_and(|p| p.task.is_finished()) {
            return Ok(());
        }
        let Some(p) = self.pending.take() else {
            return Ok(());
        };
        let (mut service, config) = services.runtime.block_on(p.task)??;
        let mut next = match Client::new(config.clone(), services.runtime.clone()) {
            Ok(c) => c,
            Err(err) => {
                services.runtime.block_on(service.stop())?;
                return Err(err);
            }
        };
        services.close()?;
        if self.remember {
            match service.remember(&config, self.saved.as_ref()) {
                Ok(v) => self.saved = Some(v),
                Err(e) => next.warning = format!("项目已打开，未保存本机模型记录。{e}"),
            }
        }
        self.remember = false;
        self.using_saved = false;
        services.current = next.app.clone();
        services.owner = Some(crate::LocalOwner::start(&services.runtime, service));
        *client = next;
        self.open = false;
        self.fields = Default::default();
        Ok(())
    }

    fn close_picker(&mut self) {
        #[cfg(windows)]
        {
            self.picker = None;
        }
    }
    fn back(&mut self) {
        self.error.clear();
        if let Some(p) = self.pending.take() {
            p.task.abort()
        } else if self.check.take().is_none() {
            self.close_picker();
            self.open = false;
        }
    }

    fn report(&mut self, e: anyhow::Error) {
        self.error = format!("{e:#}");
        self.check = None;
    }

    pub(super) fn screen(
        &mut self,
        ctx: &egui::Context,
        services: &mut WindowServices,
        c: &mut Client,
    ) {
        if let Err(e) = self.finish(services, c) {
            self.report(e);
        }
        if !self.open {
            return;
        }
        #[cfg(windows)]
        if let Some((key, receiver)) = self.picker.take() {
            match receiver.try_recv() {
                Ok(Ok(Some(path))) => {
                    self.error.clear();
                    if let Err(e) = self.fields.assign(key, path) {
                        self.report(e)
                    }
                }
                Ok(Ok(None)) => (),
                Ok(Err(e)) => self.report(e),
                Err(std::sync::mpsc::TryRecvError::Empty) => self.picker = Some((key, receiver)),
                Err(_) => self.error = "选择窗口已关闭，可以直接粘贴路径".into(),
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.back();
            return;
        }

        if self.check.is_none() && self.pending.is_none() && !self.picking() {
            for item in ctx.input(|i| i.raw.dropped_files.clone()) {
                if let Some(path) = item.path {
                    self.error.clear();
                    if let Err(err) = self.fields.drop_path(path) {
                        self.report(err)
                    }
                }
            }
        }
        egui::TopBottomPanel::top("launch-head")
            .frame(panel(PAPER, 14).stroke(Stroke::new(1_f32, BORDER)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    mark(ui, 28.);
                    ui.label(RichText::new("CodeAgent").strong().size(18.));
                    quiet(ui, "  /  本机模型");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(if self.pending.is_some() {
                                "取消启动"
                            } else if self.check.is_some() {
                                "返回修改"
                            } else {
                                "返回工作台"
                            })
                            .clicked()
                        {
                            self.back();
                        }
                    });
                });
            });
        egui::CentralPanel::default().frame(panel(PAPER,16)).show(ctx,|ui|{
           ScrollArea::vertical().id_salt(("launch-scroll",self.check.is_some(),self.pending.is_some()))
                .auto_shrink([false,false]).show(ui,|ui|{
                    ui.vertical_centered(|ui|{
                        ui.set_max_width(592.);
                        ui.add_space(((ui.available_height()-612.)*0.33).clamp(0.,72.));
                        ui.with_layout(Layout::top_down(Align::Min),|ui| {
                            if let Some(task)=&self.pending{
                                ui.add_space(100.);
                                ui.horizontal(|ui|{
                                    ui.spinner();
                                    ui.label(RichText::new("正在校验并载入模型").size(23.).strong());
                                });
                                quiet(ui,format!("已用 {} 秒。首次载入大模型可能需要几分钟。",task.started.elapsed().as_secs()));
                                ui.add_space(14.);
                                quiet(ui,"正在检查模型文件、本机服务和访问凭据。完成后将自动打开项目。");
                            }else if let Some(selection)=&self.check {
                                if confirmation(ui,selection,self.remember,self.saved.as_ref().filter(|s|s.matches(&selection.options)||self.using_saved)) && let Err(e)=self.begin(services,c){self.report(e)}
                            }else if let Err(err)=self.form(ui,c){self.report(err)}
                            if !self.error.is_empty(){
                                ui.add_space(6.);
                                ui.colored_label(ALERT,&self.error);
                            }
                        });
                    });
                });
        });
    }

    fn picking(&self) -> bool {
        #[cfg(windows)]
        return self.picker.is_some();
        #[cfg(not(windows))]
        false
    }

    fn apply_saved(&mut self) -> Result<()> {
        let saved = self.saved.as_ref().context("没有可用的模型记录")?;
        self.fields.assign(Field::Runner, saved.server.clone())?;
        self.fields.assign(Field::Weights, saved.model.clone())?;
        self.fields.vision.clear();
        self.fields.images = saved.projector.is_some();
        if let Some(projector) = &saved.projector {
            self.fields.assign(Field::Vision, projector.clone())?;
        }
        self.fields.device = saved.device.clone();
        self.fields.context = saved.context.to_string();
        self.fields.reasoning_budget = saved.reasoning_budget;
        self.fields.edit = false;
        self.remember = false;
        self.using_saved = true;
        self.error.clear();
        Ok(())
    }
    fn clear_saved_selection(&mut self) {
        self.fields = FormData {
            folder: std::mem::take(&mut self.fields.folder),
            device: "auto".into(),
            context: "16384".into(),
            ..Default::default()
        };
        self.using_saved = false;
        self.remember = false;
    }
    fn shortcut_row(&mut self, ui: &mut Ui, client: &Client) -> Result<()> {
        let Some(saved) = self.saved.as_ref() else {
            return Ok(());
        };
        let caption = saved
            .model
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("已保存的本机模型");
        let mut change = false;
        let mut apply = false;
        let mut forget = false;
        ui.horizontal(|ui| {
            quiet(ui, compact(caption, 30));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                forget = ui
                    .small_button("清除记录")
                    .on_hover_text("仅清除程序和模型路径，不删除任何文件")
                    .clicked();
                if !self.using_saved {
                    apply = ui.button("填入上次模型").clicked();
                } else {
                    change = ui.small_button("改为手动选择").clicked();
                }
            });
        });
        if forget {
            saved.forget(&client.app.config()?)?;
            self.saved = None;
            if self.using_saved {
                self.clear_saved_selection();
            }
            self.error.clear()
        } else if change {
            self.clear_saved_selection();
        } else if apply {
            self.apply_saved()?;
        }
        Ok(())
    }
    fn form(&mut self, ui: &mut Ui, client: &Client) -> Result<()> {
        ui.label(RichText::new("打开本机项目").size(26.).strong());
        quiet(ui, "选择文件或粘贴完整路径，也可以把项目和模型拖到这里。");
        ui.add_space(8.);
        input_style(ui);
        self.shortcut_row(ui, client)?;
        for key in [Field::Folder, Field::Runner, Field::Weights, Field::Vision] {
            if key == Field::Vision {
                ui.checkbox(
                    &mut self.fields.images,
                    "同时加载视觉投影文件，支持图片输入",
                );
                if !self.fields.images {
                    continue;
                }
            }
            ui.label(RichText::new(key.title()).strong());
            ui.horizontal(|ui| {
                let w = if cfg!(windows) {
                    ui.available_width() - 77.
                } else {
                    ui.available_width()
                };
                ui.add(
                    TextEdit::singleline(self.fields.field(key))
                        .desired_width(w - 20.)
                        .margin(9.)
                        .hint_text(RichText::new(key.hint()).color(MUTED)),
                );
                #[cfg(windows)]
                if ui
                    .add_enabled(
                        !self.picking(),
                        egui::Button::new("浏览…").min_size(vec2(68., 33.)),
                    )
                    .clicked()
                {
                    self.picker = Some((key, picker::open(key, ui.ctx().clone())));
                }
            });
        }
        ui.columns(2, |cols| {
            for (index, (label, value, hint)) in [
                ("运行设备", &mut self.fields.device, "auto"),
                ("上下文窗口（tokens）", &mut self.fields.context, "16384"),
            ]
            .into_iter()
            .enumerate()
            {
                let ui = &mut cols[index];
                ui.label(RichText::new(label).strong());
                ui.add(
                    TextEdit::singleline(value)
                        .desired_width(f32::INFINITY)
                        .margin(8.)
                        .hint_text(RichText::new(hint).color(MUTED)),
                );
            }
        });
        ui.add_space(3.);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("推理预算").strong());
            for (amount, name) in [(0, "关闭"), (768, "768 tokens"), (1536, "1536 tokens")] {
                ui.selectable_value(&mut self.fields.reasoning_budget, amount, name);
            }
            ui.label(RichText::new("需模型支持，启用后更慢").small().color(MUTED));
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("文件权限").strong());
            ui.selectable_value(&mut self.fields.edit, false, "只读");
            ui.selectable_value(&mut self.fields.edit, true, "每次写入前确认");
        });
        quiet(
            ui,
            "关闭命令和联网工具。窗口退出后停止服务，不修改全局配置。",
        );
        ui.checkbox(
            &mut self.remember,
            "启动成功后记住模型和设备，下次可选用（不保存项目与写入权限）",
        );
        ui.add_space(9.);
        if action(ui, "检查启动选项", !self.picking()) {
            self.error.clear();
            Self::validate_window(client)?;
            self.check = Some(self.fields.validate()?);
        }
        Ok(())
    }
}
pub(super) fn input_style(ui: &mut Ui) {
    let visuals = ui.visuals_mut();
    visuals.extreme_bg_color = RAIL;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1_f32, BORDER);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1_f32, MUTED);
    visuals.widgets.active.bg_stroke = Stroke::new(1_f32, ACCENT);
}

fn confirmation(ui: &mut Ui, s: &Selection, remember: bool, pin: Option<&Shortcut>) -> bool {
    ui.label(RichText::new("确认本机启动选项").size(26.).strong());
    quiet(ui, "启动后会在此窗口打开所选项目。");
    ui.add_space(12.);
    let o = &s.options;
    panel(RAIL, 14).corner_radius(12.).show(ui, |ui| {
        ui.set_width(ui.available_width());
        for (key, path) in [
            (Field::Folder, Some(&s.directory)),
            (Field::Runner, Some(&o.server)),
            (Field::Weights, Some(&o.model)),
            (Field::Vision, o.projector.as_ref()),
        ] {
            if let Some(path) = path {
                quiet(ui, key.title());
                let display = path.display().to_string();
                let display = if cfg!(windows) && display.as_bytes().get(5) == Some(&b':') {
                    display.trim_start_matches(r"\\?\")
                } else {
                    &display
                };
                ui.add(egui::Label::new(display).wrap().selectable(true));
            }
        }
        ui.separator();
        ui.label(format!(
            "设备   {}      上下文   {} tokens",
            o.device, o.context
        ));
        if o.reasoning_budget > 0 {
            ui.label(format!(
                "每次模型回答预留 {} 个推理 token，耗时与总用量可能增加。",
                o.reasoning_budget
            ));
        }
        ui.label(if o.edit {
            "允许逐次确认写入 · 关闭命令和联网工具"
        } else {
            "项目只读 · 关闭命令和联网工具"
        });
    });
    ui.add_space(10.);
    ui.colored_label(
        ALERT,
        "运行程序会使用当前用户权限。请核对完整路径，只启动可信来源的程序和模型。",
    );
    ui.add_space(8.);
    if let Some(s) = pin {
        quiet(
            ui,
            format!(
                "使用保存的记录，启动前校验程序和模型指纹   {}…",
                &s.fingerprint()[..12]
            ),
        );
    }
    if remember {
        quiet(ui, "将更新本机记录，保存已选程序、模型、设备与上下文设置");
    }
    action(ui, "确认并启动", true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    // Use unique, initially empty test directories with no live profile.
    struct Case(PathBuf);
    impl Case {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("codeagent-ui-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&p).unwrap();
            fs::create_dir(p.join("项目")).unwrap();
            Self(p)
        }
        fn client(&self, runtime: &Handle) -> Client {
            let config =
                ResolvedConfig::load(Some(&self.0.join("home")), &self.0.join("项目"), None)
                    .unwrap();
            Client::new(config, runtime.clone()).unwrap()
        }
    }
    impl Drop for Case {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn input_must_be_explicit_and_not_a_command() {
        let sample = Case::new();
        let folder = sample.0.join("项目");
        let model = folder.join("非默认.gguf");
        let projector = folder.join("model-mmproj.gguf");
        let server = sample.0.join(executable());
        let invalid = sample.0.join("another-program.exe");
        for file in [&model, &projector, &server, &invalid] {
            fs::write(file, b"NOT_EXECUTABLE").unwrap();
        }
        let mut data = FormData {
            context: "16384".into(),
            device: "auto".into(),
            ..Default::default()
        };
        data.drop_path(folder.clone()).unwrap();
        assert!(data.runner.is_empty());
        assert!(data.validate().is_err());
        assert!(data.drop_path(invalid.clone()).is_err());
        data.drop_path(server.clone()).unwrap();
        data.drop_path(model.clone()).unwrap();
        let read = data.validate().unwrap();
        assert!(!read.options.edit && read.options.projector.is_none());
        assert_eq!(read.directory, folder.canonicalize().unwrap());
        data.drop_path(projector.clone()).unwrap();
        data.edit = true;
        data.reasoning_budget = 768;
        let edit = data.validate().unwrap();
        assert_eq!(edit.options.reasoning_budget, 768);
        assert!(edit.options.edit);
        assert_eq!(
            edit.options.projector.unwrap(),
            projector.canonicalize().unwrap()
        );
        data.vision = data.weights.clone();
        assert!(data.validate().is_err());
        data.images = false;
        data.device = "auto --host".into();
        assert!(data.validate().is_err());
        data.device = "Vulkan1".into();
        data.context = "4095".into();
        assert!(data.validate().is_err());
        data.context = "131072".into();
        data.runner = executable().to_owned();
        assert!(data.validate().is_err());
        data.assign(Field::Runner, invalid).unwrap();
        assert!(data.validate().is_err());
    }

    fn render(
        app: &mut Launcher,
        ctx: &egui::Context,
        client: &mut Client,
        services: &mut WindowServices,
        events: Vec<egui::Event>,
        paths: Vec<PathBuf>,
    ) -> Vec<(String, egui::Rect)> {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(1280., 820.),
            )),
            events,
            dropped_files: paths
                .into_iter()
                .map(|path| egui::DroppedFile {
                    path: Some(path),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let output = ctx.run(raw, |ctx| app.screen(ctx, services, client));
        output
            .shapes
            .iter()
            .filter_map(|sh| {
                if let egui::Shape::Text(text) = &sh.shape {
                    Some((
                        text.galley.text().to_string(),
                        text.galley.rect.translate(text.pos.to_vec2()),
                    ))
                } else {
                    None
                }
            })
            .collect()
    }

    fn click(
        app: &mut Launcher,
        ctx: &egui::Context,
        client: &mut Client,
        services: &mut WindowServices,
        label: &str,
    ) {
        let view = render(app, ctx, client, services, vec![], vec![]);
        let rect = view
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("missing {label} in {view:?}"))
            .1;
        let pos = rect.center();
        assert!(pos.y <= 820. && pos.x <= 1280.);
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    modifiers: Default::default(),
                    pos,
                    pressed,
                },
            ];
            render(app, ctx, client, services, events, vec![]);
        }
    }
    #[test]
    fn native_clicks_require_confirmation_and_preserve_drafts() {
        let runtime = crate::engine_runtime().unwrap();
        let case = Case::new();
        let mut c = case.client(runtime.handle());
        let mut svc = WindowServices {
            runtime: runtime.handle().clone(),
            current: c.app.clone(),
            owner: None,
            web: None,
        };
        let (model, server) = (case.0.join("weights.gguf"), case.0.join(executable()));
        for path in [&model, &server] {
            fs::write(path, b"INVALID-TEST-FILE").unwrap();
        }
        let ctx = egui::Context::default();
        configure(&ctx);
        let mut app = Launcher::default();
        app.start_screen(&c);
        assert!(app.fields.runner.is_empty() && app.fields.weights.is_empty());
        render(
            &mut app,
            &ctx,
            &mut c,
            &mut svc,
            vec![],
            vec![model, server],
        );
        assert!(!app.fields.edit);
        click(&mut app, &ctx, &mut c, &mut svc, "每次写入前确认");
        assert!(app.fields.edit);
        c.prompt = "保留文字".into();
        click(&mut app, &ctx, &mut c, &mut svc, "检查启动选项");
        assert!(app.error.contains("草稿"));
        assert_eq!(c.prompt, "保留文字");
        c.prompt.clear();
        click(&mut app, &ctx, &mut c, &mut svc, "检查启动选项");
        assert!(app.check.is_some() && app.pending.is_none() && svc.owner.is_none());
        click(&mut app, &ctx, &mut c, &mut svc, "返回修改");
        assert!(app.check.is_none() && app.open);
        click(&mut app, &ctx, &mut c, &mut svc, "检查启动选项");
        click(&mut app, &ctx, &mut c, &mut svc, "确认并启动");
        let deadline = Instant::now() + Duration::from_secs(15);
        while app.pending.is_some() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            render(&mut app, &ctx, &mut c, &mut svc, vec![], vec![]);
        }
        assert!(app.error.contains("GGUF header"), "{}", app.error);
        assert!(svc.owner.is_none() && c.config["local_model"].is_null());
        assert!(!case.0.join("home/config.toml").exists());
        svc.close().unwrap();
    }

    #[test]
    #[ignore = "requires explicit, trusted CODEAGENT_TEST_GGUF and CODEAGENT_TEST_LLAMA_SERVER"]
    fn start_explicit_model_in_desktop() -> Result<()> {
        let runtime = crate::engine_runtime()?;
        let case = Case::new();
        let mut c = case.client(runtime.handle());
        let mut svc = WindowServices {
            runtime: runtime.handle().clone(),
            current: c.app.clone(),
            owner: None,
            web: None,
        };
        let ctx = egui::Context::default();
        configure(&ctx);
        let mut app = Launcher::default();
        let model = PathBuf::from(
            std::env::var_os("CODEAGENT_TEST_GGUF").context("set CODEAGENT_TEST_GGUF")?,
        );
        let server = PathBuf::from(
            std::env::var_os("CODEAGENT_TEST_LLAMA_SERVER")
                .context("set CODEAGENT_TEST_LLAMA_SERVER")?,
        );
        let project = case.0.join("新的项目");
        fs::create_dir(&project)?;
        app.start_screen(&c);
        app.remember = true;
        app.fields.device =
            std::env::var("CODEAGENT_TEST_DEVICE").unwrap_or_else(|_| "auto".to_string());
        render(
            &mut app,
            &ctx,
            &mut c,
            &mut svc,
            vec![],
            vec![project.clone(), model, server],
        );
        click(&mut app, &ctx, &mut c, &mut svc, "检查启动选项");
        assert!(app.check.is_some() && svc.owner.is_none(), "{}", app.error);
        click(&mut app, &ctx, &mut c, &mut svc, "确认并启动");
        let limit = Instant::now() + Duration::from_secs(290);
        while app.pending.is_some() && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(150));
            render(&mut app, &ctx, &mut c, &mut svc, vec![], vec![]);
        }
        assert!(!app.open && svc.owner.is_some(), "{}", app.error);
        assert!(c.config["local_model"]["edit"] == false && c.config["features"]["exec"] == false);
        assert_eq!(c.app.config()?.cwd.canonicalize()?, project.canonicalize()?);
        let expected = format!("CA-{}", &uuid::Uuid::new_v4().simple().to_string()[..5]);
        c.prompt = format!("Reply with only {expected}");
        c.submit(false)?;
        let limit = Instant::now() + Duration::from_secs(160);
        while c.live() && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(100));
            c.poll()?;
        }
        let ok =
            c.run["status"] == "completed" && val(&c.run["result"]["message"]).contains(&expected);
        svc.close()?;
        assert!(ok, "{}", c.warning);
        assert!(c.local_stopped());
        assert!(!case.0.join("home/config.toml").exists());
        let mut next = case.client(runtime.handle());
        let mut nextapp = Launcher::default();
        nextapp.start_screen(&next);
        assert!(nextapp.saved.is_some() && nextapp.fields.runner.is_empty());
        click(&mut nextapp, &ctx, &mut next, &mut svc, "填入上次模型");
        assert!(nextapp.using_saved && !nextapp.fields.edit && !nextapp.remember);
        assert!(nextapp.check.is_none() && nextapp.pending.is_none() && svc.owner.is_none());
        let selection = nextapp.fields.validate()?;
        assert_eq!(selection.directory, case.0.join("项目").canonicalize()?);
        assert!(nextapp.saved.as_ref().unwrap().matches(&selection.options));
        click(&mut nextapp, &ctx, &mut next, &mut svc, "清除记录");
        assert!(nextapp.saved.is_none() && nextapp.fields.runner.is_empty());
        assert!(Shortcut::load(&next.app.config()?)?.is_none());
        Ok(())
    }
}
