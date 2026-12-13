//! Native eframe front-end. UI polling and tool execution are kept separate.
mod proposal;
mod setup;
use crate::client::{Client, compact, costs, limits, mode_label, parse_budget, val};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use eframe::egui::{
    self, Align, Color32, Frame, Layout, Margin, RichText, ScrollArea, Stroke, TextEdit, Ui, Vec2,
    vec2,
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

const INK: Color32 = Color32::from_rgb(31, 35, 33);
const MUTED: Color32 = Color32::from_rgb(101, 108, 103);
const BORDER: Color32 = Color32::from_rgb(229, 231, 228);
const RAIL: Color32 = Color32::from_rgb(245, 246, 244);
const ACTIVE: Color32 = Color32::from_rgb(230, 234, 230);
const ACCENT: Color32 = Color32::from_rgb(34, 116, 94);
const ALERT: Color32 = Color32::from_rgb(157, 83, 21);
const PAPER: Color32 = Color32::WHITE;

fn configure(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // Prefer the usual Latin / monospace fonts. The regular CJK face is
    // built in, including on hosts where system fonts live in mobile assets.
    let cjk = egui::FontData::from_static(include_bytes!("../assets/CodeAgentCJK-Regular.ttf"));
    fonts.font_data.insert("CJK".into(), Arc::new(cjk));
    for family in fonts.families.values_mut() {
        family.push("CJK".into());
    }
    ctx.set_fonts(fonts);
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::light();
    style.visuals.override_text_color = Some(INK);
    style.visuals.panel_fill = PAPER;
    style.visuals.window_fill = PAPER;
    style.visuals.extreme_bg_color = PAPER;
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, BORDER);
    style.visuals.widgets.inactive.bg_fill = RAIL;
    style.visuals.widgets.inactive.weak_bg_fill = RAIL;
    style.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    style.visuals.widgets.hovered.bg_fill = ACTIVE;
    style.visuals.widgets.hovered.weak_bg_fill = ACTIVE;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1_f32, BORDER);
    style.visuals.selection.bg_fill = Color32::from_rgb(196, 230, 212);
    style.visuals.selection.stroke = Stroke::new(1.2_f32, ACCENT);
    style.visuals.hyperlink_color = ACCENT;
    style.spacing.item_spacing = vec2(7., 7.);
    style.spacing.button_padding = vec2(10., 7.);
    style.spacing.combo_width = 78.;
    style.spacing.interact_size.y = 30.;
    for font in style.text_styles.values_mut() {
        font.size = font.size.max(14.);
    }
    ctx.set_theme(egui::Theme::Light);
    ctx.set_style_of(egui::Theme::Light, style);
}

fn has_desktop_glyphs(ctx: &egui::Context) -> bool {
    ctx.fonts_mut(|fonts| {
        [
            egui::FontId::proportional(14.),
            egui::FontId::monospace(14.),
        ]
        .iter()
        .all(|id| {
            "打开本机项目文件夹权限检查记忆压缩"
                .chars()
                .all(|c| fonts.has_glyph(id, c))
        })
    })
}

fn mark(ui: &mut Ui, side: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
    let pt = |x: f32, y: f32| rect.min + vec2(x, y) * side / 40.;
    let p = ui.painter();
    for poly in [
        vec![pt(20., 3.), pt(35., 11.5), pt(35., 19.), pt(20., 10.5)],
        vec![pt(20., 3.), pt(20., 10.5), pt(11., 15.5), pt(4.5, 11.5)],
        vec![pt(4.5, 11.5), pt(11., 15.5), pt(11., 25.), pt(4.5, 29.)],
        vec![pt(4.5, 29.), pt(11., 25.), pt(20., 30.), pt(20., 37.5)],
        vec![pt(20., 37.5), pt(20., 30.), pt(35., 21.5), pt(35., 29.)],
        vec![
            pt(16., 17.5),
            pt(20., 15.),
            pt(28.5, 20.),
            pt(20., 25.),
            pt(16., 22.5),
            pt(20., 20.),
        ],
    ] {
        p.add(egui::Shape::convex_polygon(poly, ACCENT, Stroke::NONE));
    }
}
fn panel(fill: Color32, pad: i8) -> Frame {
    Frame::new().fill(fill).inner_margin(Margin::same(pad))
}
fn quiet(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).size(12.5).color(MUTED));
}
fn nav(ui: &mut Ui, label: &str, active: bool) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 34.), egui::Sense::click());
    if active || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            rect,
            7.,
            if active {
                ACTIVE
            } else {
                Color32::from_black_alpha(9)
            },
        );
    }
    let (indent, text) = if let Some((symbol, text)) = label.split_once("    ")
        && symbol.chars().count() == 1
    {
        let p = ui.painter();
        let center = rect.left_center() + vec2(19., 0.);
        let line = |x: f32, y: f32, u: f32, v: f32| {
            p.line_segment(
                [center + vec2(x, y), center + vec2(u, v)],
                Stroke::new(1.4_f32, MUTED),
            );
        };
        match symbol {
            "＋" => {
                line(-6., 0., 6., 0.);
                line(0., -6., 0., 6.);
            }
            "◷" => {
                p.circle_stroke(center, 6.4, Stroke::new(1.4_f32, MUTED));
                line(0., -4., 0., 0.);
                line(0., 0., 3., 2.);
            }
            "◴" => {
                for y in [-5., 0., 5.] {
                    line(-6., y, -4., y);
                    line(-2., y, 6., y);
                }
            }
            "↗" => {
                p.rect_stroke(
                    egui::Rect::from_center_size(center, vec2(15., 12.)),
                    2.,
                    Stroke::new(1.4_f32, MUTED),
                    egui::StrokeKind::Inside,
                );
                line(-7., -2., 7., -2.);
            }
            "◫" => {
                p.rect_stroke(
                    egui::Rect::from_center_size(center, vec2(12., 14.)),
                    2.,
                    Stroke::new(1.4_f32, MUTED),
                    egui::StrokeKind::Inside,
                );
                line(-5., 3., 5., 3.);
                line(-3., -3., 3., -3.);
            }
            "◇" => {
                for x in [-3.8, 3.8] {
                    for y in [-3.8, 3.8] {
                        p.rect_stroke(
                            egui::Rect::from_center_size(center + vec2(x, y), Vec2::splat(5.5)),
                            1.,
                            Stroke::new(1.3_f32, MUTED),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            }
            _ => {
                p.circle_stroke(center, 3., Stroke::new(1.3_f32, MUTED));
                p.circle_stroke(center, 6., Stroke::new(1.3_f32, MUTED));
                for i in 0..8 {
                    let a = i as f32 * std::f32::consts::FRAC_PI_4;
                    line(6. * a.sin(), 6. * a.cos(), 8. * a.sin(), 8. * a.cos());
                }
            }
        }
        (38., text)
    } else {
        (11., label)
    };
    let galley = ui.painter().layout_job(egui::text::LayoutJob {
        wrap: egui::text::TextWrapping {
            max_width: (rect.width() - indent - 8.).max(20.),
            max_rows: 1,
            break_anywhere: true,
            ..Default::default()
        },
        ..egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            egui::FontId::proportional(14.),
            INK,
        )
    });
    ui.painter().galley(
        rect.left_center() + vec2(indent, -galley.size().y / 2.),
        galley,
        INK,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
        .clicked()
}
fn action(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).color(PAPER))
            .fill(if enabled { INK } else { MUTED })
            .min_size(vec2(68., 31.))
            .corner_radius(9.),
    )
    .clicked()
}
fn header(panel: &str) -> &str {
    match panel {
        "files" => "项目文件",
        "preview" => "预览",
        "settings" => "工作台设置",
        "jobs" => "任务队列",
        "job" => "任务详情",
        "memory" => "项目记忆",
        "skills" => "技能",
        "changes" => "检查点",
        "rules" => "项目指令",
        "runs" => "后台会话",
        "stats" => "用量与预算",
        "git" => "Git 提交",
        "trace" => "运行记录",
        "context" => "上下文",
        "diff" => "工作区变更",
        "terminal" => "终端",
        "grep" => "搜索结果",
        _ => "会话",
    }
}
fn execution(value: &str) -> &'static str {
    match value {
        "workspace_write" => "允许项目写入",
        "read_only" => "只读",
        _ => "工具关闭",
    }
}
fn input(ui: &mut Ui, label: &str, value: &mut String, hint: &str) {
    ui.label(label);
    ui.add(
        TextEdit::singleline(value)
            .hint_text(RichText::new(hint).color(MUTED))
            .desired_width(f32::INFINITY)
            .margin(8.),
    );
}
fn optional_setting(v: &Value) -> String {
    v.as_bool().map(|b| b.to_string()).unwrap_or_default()
}

#[derive(Default)]
struct Form {
    tab: u8,
    exec: bool,
    auto_memory: bool,
    images: String,
    stream: String,
    single: String,
    model: String,
    base: String,
    key: String,
    protocol: String,
    execution: String,
    required: bool,
    memory: bool,
    patch: bool,
    window: String,
    concise: bool,
    native: bool,
    container: bool,
    network: bool,
    wsl: String,
    compact: String,
    image: String,
    revision: String,
    commit: bool,
}
struct Desktop<'a> {
    launcher: setup::Launcher,
    services: &'a mut setup::WindowServices,
    c: Client,
    sidebar: bool,
    web_revision: u64,
    web_tick: Instant,
    web_signature: Vec<(String, String, usize)>,
    filter: String,
    notekey: String,
    note: String,
    job: String,
    edit_title: String,
    form: Form,
    limit: [String; 3],
    confirm: String,
    composer_height: f32,
    first_frame: Option<Instant>,
    capture_started: Option<Instant>,
    close: Option<u32>,
    capture: Option<PathBuf>,
    capture_err: Arc<std::sync::Mutex<Option<String>>>,
}
impl Form {
    fn initial(c: &Value) -> Self {
        let g = if c["profile"].is_null() {
            &c["global"]
        } else {
            c
        };
        Self {
            tab: 0,
            exec: g["features"]["exec"] == true,
            auto_memory: g["features"]["auto_memory"] == true,
            stream: optional_setting(&g["provider"]["stream"]),
            images: optional_setting(&g["provider"]["images"]),
            single: optional_setting(&g["provider"]["single_system_message"]),
            model: val(&g["provider"]["model"]).into(),
            base: val(&g["provider"]["base_url"]).into(),
            key: val(&g["provider"]["api_key_env"]).into(),
            protocol: g["provider"]["protocol"]
                .as_str()
                .unwrap_or("responses")
                .into(),
            execution: g["tools"]["execution"]
                .as_str()
                .unwrap_or("disabled")
                .into(),
            required: g["sandbox"]["required"].as_bool().unwrap_or(true),
            memory: g["features"]["memory"] == true,
            patch: g["features"]["patch"] == true,
            window: g["provider"]["context_window"]
                .as_i64()
                .map(|x| x.to_string())
                .unwrap_or_default(),
            concise: g["provider"]["concise_instructions"] == true,
            native: g["sandbox"]["native"] == true,
            container: g["sandbox"]["appcontainer"] == true,
            network: g["sandbox"]["network"] == true,
            wsl: val(&g["sandbox"]["wsl_distribution"]).into(),
            compact: g["provider"]["auto_compact_token_limit"]
                .as_i64()
                .map(|x| x.to_string())
                .unwrap_or_default(),
            image: val(&g["sandbox"]["docker_image"]).into(),
            revision: val(&c["revision"]).into(),
            commit: false,
        }
    }
    fn fields(&self) -> Result<Value> {
        let f = self;
        let number = |s: &str| -> Result<Value> {
            if s.trim().is_empty() {
                Ok(Value::Null)
            } else {
                Ok(json!(
                    s.trim()
                        .parse::<i64>()
                        .context("上下文窗口和压缩阈值应填写整数")?
                ))
            }
        };
        Ok(json!({
            "provider.model":f.model,"provider.protocol":f.protocol,"provider.base_url":f.base,
            "provider.api_key_env":f.key,"provider.context_window":number(&f.window)?,
            "provider.auto_compact_token_limit":number(&f.compact)?,"provider.concise_instructions":f.concise,
            "provider.images":f.images,"provider.stream":f.stream,"provider.single_system_message":f.single,
            "sandbox.appcontainer":f.native&&f.container,"sandbox.network":f.network,"sandbox.native":f.native,
            "sandbox.wsl_distribution":if f.native&&!f.container{&f.wsl}else{""},
            "sandbox.required":f.required||f.native,"sandbox.docker_image":if f.native{""}else{&f.image},
            "tools.execution":f.execution,"features.memory":f.memory,"features.auto_memory":f.memory&&f.auto_memory,
            "features.exec":f.exec,"features.patch":f.patch
        }))
    }
    // Avoid turning inherited defaults into persistent, explicit permission ceilings.
    fn changes(&self, source: &Value) -> Result<Value> {
        let initial = Self::initial(source).fields()?;
        let mut changes = self.fields()?;
        if let Some(map) = changes.as_object_mut() {
            map.retain(|k, v| *v != initial[k]);
        }
        Ok(changes)
    }
}
impl Desktop<'_> {
    fn load_form(&mut self) {
        self.form = Form::initial(&self.c.config);
    }
    fn show_panel(&mut self, key: &str) {
        if self.c.panel == key {
            self.c.panel.clear();
            return;
        }
        self.confirm.clear();
        if key == "settings" {
            if self.services.web.is_some() && !self.c.local_stopped() {
                match self.c.api("state", json!({})) {
                    Ok(state) => self.c.config = state,
                    Err(e) => {
                        self.c.warning = e.to_string();
                        return;
                    }
                }
            }
            self.load_form();
        }
        self.c.load(key, json!({"id":self.c.thread,"limit":200}));
    }
    fn mirror(&mut self, ctx: &egui::Context) -> Result<()> {
        let Some(web) = &self.services.web else {
            return Ok(());
        };
        if !web.online() {
            self.c.status = "网页已断开，当前窗口仍可使用".into();
            self.web_revision = 0;
            self.web_signature.clear();
            return self.services.disconnect();
        }
        if self.launcher.open {
            return Ok(());
        }
        let revision = web.revision();
        let changed = revision != self.web_revision;
        if !changed && self.web_tick.elapsed() < Duration::from_secs(2) {
            return Ok(());
        }
        self.web_tick = Instant::now();
        let runs = self.c.api("run.list", json!({}))?;
        let signature = runs
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| {
                (
                    val(&r["id"]).to_owned(),
                    val(&r["status"]).to_owned(),
                    r["queue_length"].as_u64().unwrap_or(0) as usize,
                )
            })
            .collect::<Vec<_>>();
        let focus = self.c.pending.is_null().then(|| web.take_focus()).flatten();
        if changed || self.web_signature != signature || focus.is_some() {
            self.web_signature = signature;
            self.web_revision = revision;
            if self.c.panel == "runs" {
                self.c.panel_data = runs;
            }
            if changed && self.c.panel != "settings" && !self.c.local_stopped() {
                self.c.config = self.c.api("state", json!({}))?;
            }
            if let Some((thread, run)) = focus {
                if let Some(id) = run {
                    self.c.open_run(&id)?
                } else {
                    self.c.switch(thread)?
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            self.c.refresh()?;
        }
        Ok(())
    }
    fn rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("projects")
            .resizable(true)
            .min_width(198.)
            .max_width(360.)
            .default_width(236.)
            .frame(panel(RAIL, 13))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(3.);
                    mark(ui, 26.);
                    ui.label(RichText::new("CodeAgent").strong().size(19.));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("«").on_hover_text("收起侧栏").clicked() {
                            self.sidebar = false
                        }
                    });
                });
                ui.add_space(10.);
                let c = &mut self.c;
                if nav(ui, "＋    新建对话", c.thread.is_none() && c.run.is_null()) {
                    let res = c.switch(None);
                    c.record(res)
                }
                if nav(ui, "◷    后台会话", c.panel == "runs") {
                    c.load("runs", json!({}));
                }
                for (key, label) in [("jobs", "◴    任务队列"), ("skills", "◇    技能与指令")]
                {
                    if nav(ui, label, c.panel == key) {
                        c.load(key, json!({}));
                    }
                }
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    quiet(ui, if c.archived { "已归档" } else { "会话" });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button(if c.archived { "返回" } else { "归档" })
                            .clicked()
                        {
                            c.archived = !c.archived;
                            let r = c.refresh();
                            c.record(r);
                        }
                    });
                });
                let search = ui.add_sized(
                    [ui.available_width(), 29.],
                    TextEdit::singleline(&mut c.search)
                        .hint_text(RichText::new("搜索会话，按回车确认").color(MUTED))
                        .margin(7.),
                );
                if search.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let r = c.refresh();
                    c.record(r);
                }
                ui.horizontal(|ui| {
                    ui.add_space(4.);
                    ui.label(RichText::new(compact(val(&c.config["project"]), 25)).strong());
                });
                let available = (ui.available_height() - 132.).max(20.);
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), available),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ScrollArea::vertical()
                            .id_salt("recent")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 1.;
                                if c.sessions.is_empty() {
                                    quiet(ui, "   还没有会话");
                                }
                                for s in c.sessions.clone() {
                                    let id = val(&s["id"]);
                                    let text = val(&s["title"]);
                                    let title = if text.is_empty() { id } else { text };
                                    if nav(ui, title, c.thread.as_deref() == Some(id)) {
                                        let res = c.switch(Some(id.into()));
                                        c.record(res);
                                    }
                                }
                                if c.has_older && nav(ui, "加载更多会话", false) {
                                    let res = c.more_sessions();
                                    c.record(res);
                                }
                            });
                    },
                );
                ui.separator();
                if nav(ui, "◫    项目记忆", c.panel == "memory") {
                    c.load("memory", json!({}));
                }
                ui.horizontal(|ui| {
                    let online = self.services.online();
                    let width = ui.available_width() - if online { 44. } else { 0. };
                    ui.allocate_ui_with_layout(
                        vec2(width, 34.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            if nav(
                                ui,
                                if online {
                                    "↗    网页已连接"
                                } else {
                                    "↗    网页工作台"
                                },
                                false,
                            ) {
                                let run = if c.live() { c.run["id"].as_str() } else { None };
                                let result = self
                                    .services
                                    .bridge()
                                    .and_then(|web| web.browse(c.thread.as_deref(), run));
                                c.record(result);
                            }
                        },
                    );
                    if online
                        && ui
                            .button("×")
                            .on_hover_text("断开所有网页连接，保留桌面任务")
                            .clicked()
                    {
                        c.record(self.services.disconnect());
                        self.web_revision = 0;
                        self.web_signature.clear();
                    }
                });
                if nav(ui, "⚙    设置", c.panel == "settings") {
                    self.show_panel("settings");
                }
            });
    }
    fn narrow(&self, ctx: &egui::Context) -> bool {
        ctx.content_rect().width() < 1120. && !self.c.panel.is_empty() && self.c.panel != "terminal"
    }
    fn bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top")
            .frame(panel(PAPER, 11))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if !self.sidebar && ui.button("»").clicked() {
                        if self.narrow(ctx) {
                            self.c.panel.clear();
                        }
                        self.sidebar = true
                    }
                    let c = &mut self.c;
                    let title = c
                        .sessions
                        .iter()
                        .find(|s| Some(val(&s["id"])) == c.thread.as_deref())
                        .map(|s| val(&s["title"]))
                        .unwrap_or("新建对话");
                    quiet(
                        ui,
                        format!("{}   /", compact(val(&c.config["project"]), 18)),
                    );
                    ui.label(
                        RichText::new(compact(
                            title,
                            ((ui.available_width() - 320.) / 14.).clamp(4., 36.) as usize,
                        ))
                        .strong(),
                    );
                    if let Some(id) = c.thread.clone() {
                        ui.menu_button("•••", |ui| {
                            ui.add(
                                TextEdit::singleline(&mut self.edit_title).hint_text("会话名称"),
                            );
                            if ui.button("重命名").clicked() {
                                let r = c
                                    .api("session.rename", json!({"id":id,"title":self.edit_title}))
                                    .and_then(|_| c.refresh());
                                c.record(r);
                                ui.close();
                            }
                            if ui.button("上下文").clicked() {
                                c.load("context", json!({"id":id}));
                                ui.close();
                            }
                            if ui.button("运行记录").clicked() {
                                c.load("trace", json!({"id":id}));
                                ui.close();
                            }
                            if !c.live() {
                                if ui.button("从这里分叉").clicked() {
                                    c.fork = true;
                                    ui.close();
                                }
                                if ui.button("压缩上下文").clicked() {
                                    let r = c.submit(true);
                                    c.record(r);
                                    ui.close();
                                }
                                if ui
                                    .button(if c.archived {
                                        "恢复会话"
                                    } else {
                                        "归档会话"
                                    })
                                    .clicked()
                                {
                                    let r = c
                                        .api(
                                            if c.archived {
                                                "session.restore"
                                            } else {
                                                "session.archive"
                                            },
                                            json!({"id":id}),
                                        )
                                        .and_then(|_| c.switch(None))
                                        .and_then(|_| c.refresh());
                                    c.record(r);
                                    ui.close();
                                }
                            }
                        });
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        for (key, label) in [
                            ("diff", "变更"),
                            ("files", "文件"),
                            ("terminal", "终端"),
                            ("stats", "用量"),
                        ] {
                            if key == "terminal" && self.c.config["local_model"].is_object() {
                                continue;
                            }
                            if ui.selectable_label(self.c.panel == key, label).clicked() {
                                self.show_panel(key);
                            }
                        }
                    });
                });
            });
    }
    fn options(&mut self, ui: &mut Ui) -> Result<()> {
        let config = &self.c.config;
        if let Some(changes) = config["policy_overrides"]
            .as_object()
            .filter(|x| !x.is_empty())
        {
            let summary = changes
                .iter()
                .map(|(key, values)| {
                    let title = match key.as_str() {
                        "features.exec" => "命令执行",
                        "features.read" => "文件读取",
                        "features.search" => "搜索",
                        "features.patch" => "版本化编辑",
                        "features.auto_memory" => "自动记忆",
                        "features.mcp" => "MCP",
                        "features.hooks" => "钩子",
                        "features.web" => "网页工具",
                        "features.subagents" => "子代理",
                        "features.skills" => "技能",
                        "tools.execution" => "执行权限",
                        "tools.approval" => "审批",
                        "sandbox.required" => "强制隔离",
                        "sandbox.network" => "联网",
                        other => other,
                    };
                    let current = match &values["effective"] {
                        Value::Bool(true) => "开启",
                        Value::Bool(false) => "关闭",
                        v => match v.as_str().unwrap_or_default() {
                            "strict" => "逐次确认",
                            "read_only" => "只读",
                            "disabled" => "禁用",
                            "workspace_write" => "允许修改",
                            _ => "受限",
                        },
                    };
                    format!("{title} {current}")
                })
                .collect::<Vec<_>>()
                .join("、");
            ui.colored_label(ALERT, "策略限制了当前项目的权限");
            quiet(
                ui,
                format!("实际生效的设置为 {summary}。修改全局设置无法放宽策略。"),
            );
            ui.add_space(6.);
        }
        let local = &config["local_model"];
        if local.is_object() {
            let model = &config["provider"];
            ui.strong("本机模型");
            quiet(ui, "使用当前启动参数，退出时关闭服务。");
            ui.add_space(8.);
            ui.label(val(&model["model"]));
            ui.separator();
            for (k, v) in [
                (
                    "状态",
                    if self.c.local_stopped() {
                        "服务已退出"
                    } else {
                        "本机运行"
                    },
                ),
                ("运行设备", val(&local["device"])),
                (
                    "工作区",
                    if local["edit"] == true {
                        "每次写入单独确认"
                    } else {
                        "只读"
                    },
                ),
                (
                    "图片输入",
                    if local["images"] == true {
                        "开启"
                    } else {
                        "关闭"
                    },
                ),
                ("命令和联网工具", "关闭"),
            ] {
                ui.horizontal(|ui| {
                    ui.add_sized([103., 24.], egui::Label::new(RichText::new(k).color(MUTED)));
                    ui.label(v);
                });
            }
            ui.separator();
            ui.label(format!("上下文窗口    {} tokens", model["context_window"]));
            ui.label(format!(
                "自动压缩阈值    {} tokens",
                model["auto_compact_token_limit"]
            ));
            ui.add_space(8.);
            quiet(ui, "服务和模型文件指纹");
            if let Some(n) = local["reasoning_budget"].as_u64().filter(|v| *v > 0) {
                ui.label(format!("推理预算    每次回答 {n} tokens"));
            }
            ui.monospace(val(&local["fingerprint"]));
            ui.add_space(8.);
            quiet(
                ui,
                "要换模型或调整权限，请关闭窗口并重新启动。全局设置可从普通桌面入口修改。",
            );
            return Ok(());
        }
        setup::input_style(ui);
        let readonly = !config["profile"].is_null();
        if readonly {
            quiet(ui, "已选择配置方案。请从未指定方案的桌面窗口修改全局配置。");
        }
        let f = &mut self.form;
        let mut open = false;
        ui.horizontal_wrapped(|ui| {
            for (tab, name) in [(0, "模型服务"), (1, "权限与隔离"), (2, "高级")] {
                ui.selectable_value(&mut f.tab, tab, name);
            }
        });
        ui.add_space(4.);
        ui.add_enabled_ui(!f.commit && !readonly, |ui| match f.tab {
            0 => {
                if !readonly {
                    panel(RAIL, 10).corner_radius(10.).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.strong("离线运行");
                            if ui.button("打开本机模型").clicked() {
                                open = true
                            }
                        });
                        quiet(ui, "选择 GGUF 文件，退出时释放模型。");
                    });
                    ui.add_space(4.);
                }
                ui.strong("连接模型服务");
                ui.horizontal(|ui| {
                    ui.label("协议");
                    egui::ComboBox::from_id_salt("protocol")
                        .selected_text(&f.protocol)
                        .show_ui(ui, |ui| {
                            for p in ["responses", "chat_completions", "anthropic_messages"] {
                                ui.selectable_value(&mut f.protocol, p.into(), p);
                            }
                        });
                });
                for (label, value, hint) in [
                    ("模型 ID", &mut f.model, "服务提供的模型名称"),
                    ("服务地址", &mut f.base, "https://…/v1"),
                    (
                        "凭据环境变量名（可选）",
                        &mut f.key,
                        "只填变量名称，不要填密钥",
                    ),
                ] {
                    input(ui, label, value, hint);
                }
            }
            1 => {
                ui.strong("文件和工具");
                egui::ComboBox::from_id_salt("execution")
                    .selected_text(execution(&f.execution))
                    .show_ui(ui, |ui| {
                        for p in ["disabled", "read_only", "workspace_write"] {
                            ui.selectable_value(&mut f.execution, p.into(), execution(p));
                        }
                    });
                ui.checkbox(&mut f.memory, "项目记忆");
                if f.memory {
                    ui.checkbox(&mut f.auto_memory, "运行前自动召回相关记忆");
                }
                ui.checkbox(&mut f.patch, "允许版本化编辑");
                ui.checkbox(&mut f.exec, "启用命令工具");
                ui.separator();
                ui.strong("执行隔离");
                ui.checkbox(&mut f.native, "系统原生隔离");
                if f.native {
                    f.required = true;
                }
                ui.add_enabled(!f.native, egui::Checkbox::new(&mut f.required, "强制隔离"));
                if cfg!(windows) && f.native {
                    ui.checkbox(&mut f.container, "Windows 应用容器");
                    if f.container {
                        quiet(
                            ui,
                            "只向命令提供临时项目副本。禁用网络，不会自动写回命令修改。",
                        );
                    } else {
                        input(ui, "WSL 发行版", &mut f.wsl, "Ubuntu（需安装 bubblewrap）");
                    }
                }
                if !f.native {
                    input(
                        ui,
                        "Docker 镜像（可选）",
                        &mut f.image,
                        "已安装的镜像名或摘要",
                    );
                }
                if f.native && f.container {
                    f.required = true;
                    f.network = false;
                } else {
                    ui.checkbox(&mut f.network, "允许命令联网");
                }
                if f.exec && !f.required && !f.native && f.image.trim().is_empty() {
                    ui.colored_label(ALERT, "未隔离，命令将使用当前用户的主机权限。");
                }
            }
            _ => {
                ui.strong("上下文");
                input(ui, "上下文窗口", &mut f.window, "跟随模型默认值");
                input(ui, "自动压缩阈值", &mut f.compact, "跟随上下文窗口");
                ui.checkbox(&mut f.concise, "精简基础指令");
                ui.separator();
                ui.strong("协议兼容性");
                for (label, key, choice) in [
                    ("流式输出", "stream", &mut f.stream),
                    ("图片输入", "images", &mut f.images),
                    ("单条系统消息", "single", &mut f.single),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        for (code, name) in [("", "默认"), ("true", "开启"), ("false", "关闭")]
                        {
                            ui.push_id((key, code), |ui| {
                                ui.selectable_value(choice, code.into(), name);
                            });
                        }
                    });
                }
            }
        });
        if open {
            self.launcher.start_screen(&self.c);
        }
        Ok(())
    }

    fn save_options(&mut self, ui: &mut Ui) -> Result<()> {
        let f = &mut self.form;
        if f.commit {
            ui.colored_label(ALERT, "即将更新全局设置，请核对服务地址和权限。");
            let mut save = false;
            ui.horizontal_wrapped(|ui| {
                save = action(ui, "确认保存", true);
                if ui.button("返回修改").clicked() {
                    f.commit = false;
                }
            });
            if save {
                f.commit = false;
                let changes = f.changes(&self.c.config)?;
                if changes.as_object().is_some_and(serde_json::Map::is_empty) {
                    self.c.panel.clear();
                    return Ok(());
                }
                self.c.config = self.c.api(
                    "settings.save",
                    json!({"revision":f.revision,"changes":changes}),
                )?;
                self.c.warning.clear();
                self.c.status = "已保存设置".into();
                self.c.panel.clear();
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                if action(ui, "保存更改", self.c.config["profile"].is_null()) {
                    f.commit = true;
                }
                quiet(ui, "全局配置 · 下次运行生效");
            });
        }
        Ok(())
    }
    fn contents(&mut self, ui: &mut Ui) -> Result<()> {
        if self.c.panel == "settings" {
            return self.options(ui);
        }
        let c = &mut self.c;
        let key = c.panel.clone();
        let v = c.panel_data.clone();
        if !c.panel_error.is_empty() {
            ui.colored_label(ALERT, &c.panel_error);
            if ui.button("打开设置").clicked() {
                self.show_panel("settings");
            }
            return Ok(());
        }
        if v.is_null() {
            ui.spinner();
            return Ok(());
        }
        match key.as_str() {
            "files" | "grep" => {
                let input = ui.add(
                    TextEdit::singleline(&mut self.filter)
                        .hint_text("输入正则表达式，按回车搜索")
                        .desired_width(f32::INFINITY)
                        .margin(7.),
                );
                if input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if self.filter.is_empty() {
                        c.load("files", json!({"limit":200}));
                    } else {
                        c.load("grep", json!({"pattern":self.filter}));
                    }
                }
                if key == "grep" && ui.button("返回文件列表").clicked() {
                    self.filter.clear();
                    c.load("files", json!({"limit":200}));
                }
                if let Some(rows) = v["results"].as_array() {
                    if rows.is_empty() {
                        quiet(ui, "没有匹配的文件");
                    }
                    for row in rows {
                        let name = row.as_str().unwrap_or_else(|| val(&row["path"]));
                        if nav(ui, name, false) {
                            c.load("preview", json!({"path":name}));
                        }
                        if let Some(text) = row["text"].as_str() {
                            quiet(ui, format!("{}    {}", row["line"], compact(text, 140)));
                        }
                    }
                    if v["truncated"] == true {
                        quiet(ui, "已显示部分结果，请缩小搜索范围。");
                    }
                }
            }
            "preview" => {
                let name = val(&v["path"]);
                ui.label(RichText::new(name).strong());
                quiet(
                    ui,
                    format!("{} B · {}", v["bytes"], compact(val(&v["sha256"]), 10)),
                );
                ui.horizontal(|ui| {
                    if ui.button("‹ 返回").clicked() {
                        c.load("files", json!({"limit":200}));
                    }
                    if action(
                        ui,
                        "引用到对话",
                        !c.live()
                            && (v["kind"] == "image" || v["bytes"].as_u64().unwrap_or(0) <= 65536),
                    ) {
                        c.attachments.retain(|r| r["path"] != name);
                        c.attachments
                            .push(json!({"kind":v["kind"],"path":name,"sha256":v["sha256"]}));
                    }
                });
                if let Some(text) = v["text"].as_str() {
                    ui.monospace(&text[..text.floor_char_boundary(text.len().min(64000))]);
                }
                if v["kind"] == "image" {
                    let key = egui::Id::new(("image", val(&v["sha256"])));
                    let texture = ui
                        .ctx()
                        .data_mut(|data| data.get_temp::<egui::TextureHandle>(key));
                    let handle = if let Some(t) = texture {
                        t
                    } else {
                        use base64::Engine;
                        let data = base64::engine::general_purpose::STANDARD
                            .decode(val(&v["src"]).split_once(',').context("image data")?.1)?;
                        let im = image::load_from_memory(&data)?
                            .thumbnail(1200, 1200)
                            .to_rgba8();
                        let img = egui::ColorImage::from_rgba_unmultiplied(
                            [im.width() as usize, im.height() as usize],
                            im.as_raw(),
                        );
                        let t = ui.ctx().load_texture("preview", img, Default::default());
                        ui.ctx().data_mut(|d| d.insert_temp(key, t.clone()));
                        t
                    };
                    ui.add(egui::Image::from_texture(&handle).max_width(ui.available_width()));
                }
            }
            "diff" | "git" => {
                ui.horizontal(|ui| {
                    if ui.button("差异").clicked() {
                        c.load("diff", json!({}));
                    }
                    if ui.button("提交").clicked() {
                        c.load("git", json!({}));
                    }
                    if ui.button("检查点").clicked() {
                        c.load("changes", json!({}));
                    }
                    if ui.button("审查").clicked() {
                        c.mode = "review".into();
                        c.prompt = "请审查当前变更，列出问题及验证方法。".into();
                    }
                });
                let text = val(&v["text"]);
                ui.spacing_mut().item_spacing.y = 1.;
                for line in text.lines() {
                    let color = if line.starts_with('+') {
                        ACCENT
                    } else if line.starts_with('-') {
                        Color32::from_rgb(180, 57, 55)
                    } else {
                        INK
                    };
                    ui.add(
                        egui::Label::new(RichText::new(line).color(color).monospace().size(13.))
                            .wrap(),
                    );
                }
            }
            "changes" => {
                if ui.button("‹ 返回差异").clicked() {
                    c.load("diff", json!({}));
                }
                if let Some(list) = v.as_array() {
                    if list.is_empty() {
                        quiet(ui, "还没有检查点");
                    }
                    for row in list {
                        let id = val(&row["id"]);
                        if nav(
                            ui,
                            &format!(
                                "{}   {}",
                                val(&row["files"][0]["path"]),
                                val(&row["status"])
                            ),
                            false,
                        ) {
                            c.load("changes", json!({"id":id}));
                        }
                    }
                } else {
                    let id = val(&v["edit"]["id"]);
                    for file in v["diff"].as_array().into_iter().flatten() {
                        ui.monospace(val(&file["unified"]));
                    }
                    if v["edit"]["status"] == "applied" {
                        if self.confirm == id {
                            if action(ui, "确认按检查点回退", true) {
                                c.api("rewind", json!({"id":id}))?;
                                self.confirm.clear();
                                c.load("changes", json!({}));
                            }
                        } else if ui.button("回退此修改").clicked() {
                            self.confirm = id.into();
                        }
                    }
                }
            }
            "memory" => {
                ui.add(
                    TextEdit::singleline(&mut self.notekey)
                        .hint_text("记忆标题")
                        .margin(7.)
                        .desired_width(f32::INFINITY),
                );
                ui.add(
                    TextEdit::multiline(&mut self.note)
                        .hint_text("稳定的项目约定和已核实的事实")
                        .desired_rows(4)
                        .margin(7.)
                        .desired_width(f32::INFINITY),
                );
                if action(
                    ui,
                    "保存记忆",
                    !self.note.trim().is_empty() && !self.notekey.trim().is_empty(),
                ) {
                    c.api(
                        "memory.set",
                        json!({"key":self.notekey,"value":self.note,"previous":v[&self.notekey]}),
                    )?;
                    self.notekey.clear();
                    self.note.clear();
                    c.load("memory", json!({}));
                }
                for (k, note) in v.as_object().into_iter().flatten() {
                    ui.separator();
                    ui.strong(k);
                    ui.label(val(note));
                    if ui.small_button("编辑").clicked() {
                        self.notekey = k.clone();
                        self.note = val(note).into();
                    }
                    if self.confirm == *k {
                        if ui.small_button("确认删除").clicked() {
                            c.api("memory.forget", json!({"key":k,"previous":note}))?;
                            self.confirm.clear();
                            c.load("memory", json!({}));
                        }
                    } else if ui.small_button("删除").clicked() {
                        self.confirm = k.clone();
                    }
                }
            }
            "skills" | "rules" => {
                ui.horizontal(|ui| {
                    if ui.button("技能").clicked() {
                        c.load("skills", json!({}));
                    }
                    if ui.button("指令").clicked() {
                        c.load("rules", json!({}));
                    }
                });
                let items = v.as_array().context("invalid catalog")?;
                if items.is_empty() {
                    quiet(ui, "暂无可用条目，请检查配置与项目目录。");
                }
                for item in items {
                    ui.separator();
                    quiet(ui, val(&item["path"]));
                    if key == "skills" {
                        if item["activation"]["user_invocable"] == false {
                            quiet(ui, format!("{} · 仅供模型发现", val(&item["name"])));
                        } else if nav(ui, val(&item["name"]), false) {
                            c.attachments.push(json!({"name":item["name"]}));
                        }
                        ui.label(val(&item["description"]));
                    } else {
                        ui.label(val(&item["text"]));
                    }
                }
            }
            "jobs" => {
                ui.add(
                    TextEdit::multiline(&mut self.job)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("新建只读任务"),
                );
                if action(ui, "添加任务", !self.job.trim().is_empty()) {
                    let job = c.api(
                        "job.create",
                        json!({"plan":{"steps":[{"name":"task","prompt":self.job}],"max_runs":3}}),
                    )?;
                    self.job.clear();
                    c.load("job", job);
                }
                for row in v.as_array().into_iter().flatten() {
                    if nav(
                        ui,
                        &format!("{}   {}", compact(val(&row["id"]), 10), row["states"]),
                        false,
                    ) {
                        c.load("job", json!({"id":row["id"]}));
                    }
                }
            }
            "job" => {
                let p = json!({"id":v["id"]});
                if ui.button("‹ 返回任务队列").clicked() {
                    c.load("jobs", json!({}));
                }
                ui.label(val(&v["plan"]["steps"][0]["prompt"]));
                quiet(ui, format!("已执行 {} 次", v["attempts"]));
                ui.monospace(v["states"].to_string());
                ui.monospace(v["reports"].to_string());
                if action(
                    ui,
                    "启动",
                    v["paused"] != true
                        && v["cancelled"] != true
                        && v["worker_active"] != true
                        && v["worker"]["status"] != "running",
                ) {
                    c.api("job.run", p.clone())?;
                    c.load("job", p.clone());
                }
                if v["config_changed"] == true && ui.button("核对设置后，授权当前配置").clicked()
                {
                    c.api("job.authorize", p.clone())?;
                    c.load("job", p.clone());
                }
                if v["cancelled"] != true && ui.button("取消任务").clicked() {
                    c.api("job.cancel", p.clone())?;
                    c.load("job", p.clone());
                }
                quiet(
                    ui,
                    format!(
                        "已执行 {} 步，{} tokens",
                        v["attempts"], v["usage"]["tokens"]
                    ),
                );
                let paused = v["paused"] == true;
                if ui.button(if paused { "恢复" } else { "暂停" }).clicked() {
                    c.api(if paused { "job.resume" } else { "job.pause" }, p.clone())?;
                    c.load("job", p.clone());
                }
                if ui.button("刷新").clicked() {
                    c.load("job", p);
                }
            }
            "runs" => {
                for item in v.as_array().into_iter().flatten() {
                    if nav(ui, &crate::client::run_caption(item), false) {
                        c.open_run(val(&item["id"]))?;
                    }
                }
                if ui.button("刷新").clicked() {
                    c.load("runs", json!({}));
                }
            }
            "stats" => {
                ui.label(format!(
                    "已知用量  {} tokens  ·  {}",
                    v["known_tokens"],
                    costs(&v)
                ));
                quiet(
                    ui,
                    format!(
                        "各会话累计，含继承上下文 · {} 个会话费用未知",
                        v["unknown_cost_threads"]
                    ),
                );
                if let Some(p95) = v["elapsed_ms"]["p95"].as_u64() {
                    quiet(
                        ui,
                        format!("每轮中位数 {} ms · P95 {p95} ms", v["elapsed_ms"]["p50"]),
                    );
                }
                ui.separator();
                ui.label("下次执行仅允许修改这些文件");
                quiet(
                    ui,
                    "每行一个相对路径，用 / 分隔。允许读取其他文件，关闭命令工具、MCP 和委派。留空取消本项限制。",
                );
                ui.add_enabled(
                    !c.live(),
                    TextEdit::multiline(&mut c.edit_files)
                        .desired_width(f32::INFINITY)
                        .desired_rows(2)
                        .hint_text("src/app.py"),
                );
                if !c.edit_files.is_empty() && action(ui, "清空文件限制", !c.live()) {
                    c.edit_files.clear();
                }
                ui.separator();
                ui.label("后续任务预算");
                quiet(ui, limits(&c.budget));
                for (slot, label) in
                    self.limit
                        .iter_mut()
                        .zip(["token 上限", "工具调用次数", "费用上限（美元）"])
                {
                    ui.add(TextEdit::singleline(slot).hint_text(label));
                }
                quiet(ui, "留空以取消对应上限。费用预算需要配置单价。");
                if action(ui, "应用预算", true) {
                    c.budget = parse_budget(&self.limit.each_ref().map(String::as_str))?;
                    c.status = "已更新后续任务预算".into();
                }
                for item in v["threads"].as_array().into_iter().flatten() {
                    ui.separator();
                    quiet(ui, val(&item["thread_id"]));
                    ui.label(format!(
                        "{} 轮 · {} 次工具调用 · {} ms",
                        item["turns"], item["tool_calls"], item["elapsed_ms"]
                    ));
                }
            }
            "context" => {
                for s in super::client::context_lines(&v) {
                    ui.label(s);
                }
                for item in v["checkpoints"].as_array().into_iter().flatten() {
                    ui.separator();
                    ui.collapsing(
                        format!(
                            "第 {} 次压缩  ·  {} 字节",
                            item["number"], item["summary_bytes"]
                        ),
                        |ui| {
                            quiet(ui, val(&item["time"]));
                            ui.label(
                                item["summary_preview"]
                                    .as_str()
                                    .unwrap_or("已隐藏可能含敏感内容的摘要"),
                            );
                            quiet(
                                ui,
                                format!(
                                    "{} 个保留项 · SHA-256 {}",
                                    item["retained_items"],
                                    val(&item["summary_sha256"])
                                ),
                            );
                        },
                    );
                }
                if ui.button("刷新").clicked() {
                    c.load("context", json!({"id":c.thread}));
                }
            }
            "trace" => {
                for r in v["unconfirmed_tools"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| r["review_required"] == true)
                {
                    let id = val(&r["event_id"]);
                    ui.colored_label(ALERT, "此操作的结果待核对");
                    ui.monospace(format!("{} · {}", val(&r["data"]["tool"]), id));
                    ui.collapsing("执行信息", |ui| {
                        ui.monospace(serde_json::to_string_pretty(r).unwrap_or_default());
                    });
                    quiet(ui, "核对后记录实际结果。记录不可撤回，不会重复执行或回滚。");
                    for (choice, label) in [
                        ("applied", "已生效"),
                        ("not-applied", "未生效"),
                        ("unknown", "仍无法确定"),
                    ] {
                        let pick = format!("{id}/{choice}");
                        if self.confirm == pick {
                            if action(ui, &format!("确认记录为「{label}」"), true) {
                                c.api(
                                    "trace.acknowledge",
                                    json!({"id":c.thread,"event_id":id,"outcome":choice}),
                                )?;
                                self.confirm.clear();
                                c.warning.clear();
                                c.load("trace", json!({"id":c.thread}));
                            }
                        } else if ui.button(label).clicked() {
                            self.confirm = pick;
                        }
                    }
                    ui.separator();
                }
                if v["review_required"] == false
                    && v["active"] == false
                    && v["unfinished_runs"]
                        .as_array()
                        .is_some_and(|r| !r.is_empty())
                    && ui.button("从中断会话分叉").clicked()
                {
                    c.fork = true;
                    c.panel.clear();
                }
                for row in v["events"].as_array().into_iter().flatten() {
                    ui.collapsing(format!("{}   {}", row["seq"], val(&row["kind"])), |ui| {
                        ui.monospace(row["data"].to_string());
                    });
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn detail(&mut self, ctx: &egui::Context) {
        if self.c.panel.is_empty() {
            return;
        }
        if self.c.panel == "terminal" {
            egui::TopBottomPanel::bottom("terminal")
                .resizable(true)
                .default_height(245.)
                .frame(panel(PAPER, 10))
                .show(ctx, |ui| {
                    let c = &mut self.c;
                    ui.horizontal(|ui| {
                        ui.strong("终端");
                        if c.terminal.is_null() || c.terminal["finished"] == true {
                            if !c.config["local_model"].is_null() {
                                quiet(ui, "本机模型模式已关闭命令执行。");
                            } else if ui.button("启动本机终端").clicked() {
                                let r = c.start_terminal();
                                c.record(r);
                            }
                            if !c.terminal.is_null() {
                                quiet(ui, format!("退出状态 {}", c.terminal["exit"]));
                            }
                        } else if ui.button("停止").clicked() {
                            let r = c
                                .api("terminal.stop", json!({"id":c.terminal["id"]}))
                                .map(|_| ());
                            c.record(r);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("×").clicked() {
                                c.panel.clear();
                            }
                        });
                    });
                    ScrollArea::vertical()
                        .id_salt("console")
                        .stick_to_bottom(true)
                        .max_height((ui.available_height() - 40.).max(40.))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.monospace(crate::safe_text(&c.output));
                        });
                    let line = ui.add_enabled(
                        c.terminal.is_object() && c.terminal["finished"] != true,
                        TextEdit::singleline(&mut c.input)
                            .hint_text("输入命令并按回车")
                            .desired_width(f32::INFINITY)
                            .margin(7.),
                    );
                    if line.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let r = c.send_terminal();
                        c.record(r);
                        line.request_focus();
                    }
                });
            return;
        }
        egui::SidePanel::right("inspector")
            .default_width(378.)
            .width_range(265.0..=(ctx.available_rect().width() - 445.).clamp(265., 560.))
            .resizable(true)
            .frame(panel(PAPER, 14).stroke(Stroke::new(1_f32, BORDER)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(header(&self.c.panel));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("×").clicked() {
                            self.c.panel.clear();
                        }
                    });
                });
                ui.separator();
                if self.c.panel == "settings" && self.c.config["local_model"].is_null() {
                    let reserve = if self.form.commit { 102. } else { 54. };
                    ScrollArea::vertical()
                        .id_salt(("config", self.form.tab))
                        .max_height((ui.available_height() - reserve).max(60.))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let result = self.options(ui);
                            self.c.record(result);
                        });
                    ui.separator();
                    let result = self.save_options(ui);
                    self.c.record(result);
                    return;
                }
                ScrollArea::vertical()
                    .id_salt(("details", &self.c.panel))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let r = self.contents(ui);
                        self.c.record(r);
                    });
            });
    }
    fn composer(&mut self, ui: &mut Ui, fresh: bool) {
        let c = &mut self.c;
        if !c.warning.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ALERT, compact(&c.warning, 280));
                if ui.small_button("关闭").clicked() {
                    c.warning.clear();
                }
            });
        }
        if !c.pending.is_null() {
            panel(RAIL, 12).corner_radius(12.).show(ui, |ui| {
                let approval = c.pending["kind"] == "approval";
                ui.set_width(ui.available_width());
                proposal::present(ui, &c.pending);
                ui.horizontal(|ui| {
                    if approval {
                        if ui.button("拒绝").clicked() {
                            let r = c.respond("no");
                            c.record(r);
                        }
                        if action(ui, "允许一次", true) {
                            let r = c.respond("yes");
                            c.record(r);
                        }
                    } else {
                        ui.text_edit_singleline(&mut c.answer);
                        if action(ui, "提交", true) {
                            let r = c.respond(&c.answer.clone());
                            c.record(r);
                        }
                    }
                });
            });
        }
        if c.fork || !c.attachments.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if c.fork && ui.button("从当前会话分叉  ×").clicked() {
                    c.fork = false;
                }
                let mut remove = None;
                for (idx, r) in c.attachments.iter().enumerate() {
                    let name = r["name"].as_str().unwrap_or_else(|| val(&r["path"]));
                    if ui.button(format!("{}  ×", compact(name, 32))).clicked() {
                        remove = Some(idx);
                    }
                }
                if let Some(i) = remove {
                    c.attachments.remove(i);
                }
            });
        }
        let mut open_settings = false;
        let mut open_launcher = false;
        let mut send = false;
        let issues = c.config["issues"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| match val(v) {
                "provider_not_configured" => "需设置模型和服务地址",
                "local_model_exited" => "本机模型已退出，请重新启动",
                "credential_missing" => "凭据环境变量不可用",
                "sandbox_unavailable" => "需配置隔离环境",
                "engine_disabled" => "引擎已停用",
                _ => "请检查运行配置",
            })
            .collect::<Vec<_>>()
            .join("，");
        Frame::new()
            .fill(PAPER)
            .stroke(Stroke::new(1_f32, Color32::from_rgb(211, 215, 211)))
            .corner_radius(17.)
            .inner_margin(13.)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let live = c.live();
                if !c.queue_items().is_empty() {
                    ui.horizontal(|ui| {
                        let count = c.queue_items().len();
                        let held = c.run["queue_held"].is_string();
                        ui.menu_button(
                            if held {
                                format!("已暂停 · {count} 条")
                            } else {
                                format!("排队中 · {count} 条")
                            },
                            |ui| {
                                ui.set_max_width(380.);
                                quiet(ui, "点击取回编辑，退出服务后清空");
                                let mut selected = None;
                                for (i, item) in c.queue_items().iter().enumerate() {
                                    if ui
                                        .button(format!(
                                            "{}   {}",
                                            i + 1,
                                            compact(val(&item["prompt"]), 50)
                                        ))
                                        .clicked()
                                    {
                                        selected = Some(i);
                                        ui.close();
                                    }
                                }
                                if let Some(i) = selected {
                                    match c.withdraw(i) {
                                        Ok(t) => {
                                            if !c.prompt.is_empty() {
                                                c.prompt.push('\n');
                                            }
                                            c.prompt.push_str(&t);
                                        }
                                        Err(e) => c.warning = e.to_string(),
                                    }
                                }
                            },
                        );
                        quiet(ui, compact(val(&c.run["queue"][0]["prompt"]), 28));
                    });
                }
                let response = ScrollArea::vertical()
                    .id_salt("prompt-scroll")
                    .auto_shrink([false, true])
                    .max_height(if c.pending.is_null() { 156. } else { 78. })
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut c.prompt)
                                .frame(false)
                                .desired_width(f32::INFINITY)
                                .desired_rows(if fresh { 4 } else { 3 })
                                .hint_text(if live {
                                    "补充指令"
                                } else {
                                    "描述任务，或添加项目文件与技能"
                                }),
                        )
                    })
                    .inner;
                if response.has_focus()
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter))
                {
                    send = true;
                }
                ui.horizontal(|ui| {
                    if ui.button("＋").on_hover_text("添加文件或图片").clicked() {
                        c.load("files", json!({"limit":200}));
                    }
                    egui::ComboBox::from_id_salt("mode")
                        .width(68.)
                        .selected_text(mode_label(&c.mode))
                        .show_ui(ui, |ui| {
                            for k in ["work", "plan", "review", "investigate"] {
                                ui.selectable_value(&mut c.mode, k.to_owned(), mode_label(k));
                            }
                        });
                    let label = c.config["roles"][&c.mode]
                        .as_str()
                        .or_else(|| c.config["provider"]["model"].as_str())
                        .unwrap_or("选择模型");
                    if ui.available_width() > (if live { 325. } else { 215. })
                        && ui.button(compact(label, 22)).clicked()
                    {
                        open_settings = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ready = (!c.prompt.trim().is_empty() && c.pending.is_null())
                            && (if c.live() {
                                c.run["can_steer"] == true
                            } else {
                                issues.is_empty()
                            });
                        if action(ui, if c.live() { "补充" } else { "发送   ↑" }, ready) {
                            send = true;
                        }
                        if c.run["can_queue"] == true
                            && live
                            && ui
                                .add_enabled(!c.prompt.trim().is_empty(), egui::Button::new("排队"))
                                .on_hover_text("本轮成功后另开一轮，沿用当前任务模式和单轮预算")
                                .clicked()
                        {
                            let text = c.prompt.clone();
                            match c.enqueue(&text) {
                                Ok(()) => c.prompt.clear(),
                                Err(e) => c.warning = e.to_string(),
                            }
                        }
                        if c.live() && ui.button("停止").clicked() {
                            let r = c.cancel();
                            c.record(r);
                        }
                    });
                });
            });
        ui.horizontal_wrapped(|ui| {
            let mode = match val(&c.config["tools"]["execution"]) {
                "read_only" => "只读",
                "workspace_write" => "可编辑",
                _ => "工具关闭",
            };
            let sandbox = match val(&c.config["isolation"]) {
                "unisolated" => "主机",
                "docker" => "Docker",
                "native" => "系统隔离",
                "wsl" => "WSL 2",
                "appcontainer" => "应用容器",
                "unavailable" => "隔离不可用",
                _ => "未配置隔离",
            };
            if c.config["local_model"].is_object() {
                quiet(ui, format!("本机模型  ·  {mode}  ·  命令关闭"));
            } else {
                quiet(ui, format!("{sandbox}  ·  {mode}"));
            }
            let scope = c.show_edit_scope();
            if !scope.is_empty() {
                ui.label(compact(&scope, 42)).on_hover_text(scope);
            }
            if c.status.is_empty() {
                quiet(ui, "   Ctrl + Enter 发送");
                if c.config["local_model"].is_object() {
                    quiet(ui, "  ·  关闭窗口后释放模型");
                }
            } else {
                quiet(ui, &c.status);
            }
        });
        if !issues.is_empty() && !c.live() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ALERT, format!("暂时无法发送，{issues}。"));
                if c.config["profile"].is_null()
                    && c.config["local_model"].is_null()
                    && c.config["provider"]["model"].is_null()
                {
                    open_launcher = action(ui, "打开本机模型", true);
                    open_settings = ui.button("连接服务").clicked() || send;
                } else if action(ui, "去设置", true) || send {
                    open_settings = true;
                }
            });
        } else if send {
            let r = c.submit(false);
            c.record(r);
        }
        if open_launcher {
            self.launcher.start_screen(&self.c);
        } else if open_settings && self.c.panel != "settings" {
            self.show_panel("settings");
        }
    }
    fn chat(&mut self, ctx: &egui::Context) {
        let fresh = self.c.messages.is_empty() && self.c.thread.is_none() && !self.c.live();
        egui::CentralPanel::default()
            .frame(panel(PAPER, 14))
            .show(ctx, |ui| {
                let w = ui.available_width().min(748.);
                ui.vertical_centered(|ui| {
                    ui.set_max_width(w);
                    if fresh {
                        ui.add_space(((ui.available_height() - 436.) * 0.45).max(5.));
                        mark(ui, 48.);
                        ui.add_space(4.);
                        ui.label(RichText::new("今天想做点什么？").size(29.).strong());
                        quiet(ui, val(&self.c.config["project"]));
                        ui.add_space(16.);
                    } else {
                        let reserve = self.composer_height.max(156.) + 21.;
                        ScrollArea::vertical()
                            .id_salt(("conversation", &self.c.thread))
                            .stick_to_bottom(true)
                            .auto_shrink([false, false])
                            .max_height((ui.available_height() - reserve).max(60.))
                            .show(ui, |ui| {
                                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                    if self.c.before > 0
                                        && !self.c.live()
                                        && ui.button(self.c.earlier_label()).clicked()
                                    {
                                        let result = self.c.earlier().map(|_| ());
                                        self.c.record(result);
                                    }
                                    for (i, (role, text)) in self.c.messages.iter().enumerate() {
                                        match role.as_str() {
                                            "user" => {
                                                ui.with_layout(
                                                    Layout::top_down(Align::Max),
                                                    |ui| {
                                                        panel(RAIL, 12).corner_radius(14.).show(
                                                            ui,
                                                            |ui| {
                                                                ui.set_max_width(w * 0.83);
                                                                ui.label(text);
                                                            },
                                                        );
                                                    },
                                                );
                                            }
                                            "tool" => {
                                                ui.push_id(i, |ui| proposal::tool_trace(ui, text));
                                            }
                                            "notice" => quiet(ui, text),
                                            "output" => {
                                                ui.push_id(i, |ui| {
                                                    ui.collapsing("工具输出", |ui| {
                                                        ui.monospace(text);
                                                    })
                                                });
                                            }
                                            _ => {
                                                ui.label(text);
                                                ui.add_space(9.);
                                            }
                                        }
                                    }
                                    if !self.c.partial.is_empty() {
                                        ui.label(&self.c.partial);
                                    }
                                    if self.c.live() && self.c.pending.is_null() {
                                        ui.spinner();
                                    }
                                });
                            });
                    }
                    let input = ui.allocate_ui_with_layout(
                        vec2(w, 0.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(w);
                            self.composer(ui, fresh)
                        },
                    );
                    let measured = input.response.rect.height();
                    if (measured - self.composer_height).abs() >= 0.5 {
                        self.composer_height = measured;
                        ctx.request_repaint();
                    }
                    if fresh {
                        ui.add_space(14.);
                        ui.allocate_ui_with_layout(
                            vec2(340_f32.min(w), 36.),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                for (idx, label, mode, text) in [
                                    (
                                        0,
                                        "了解项目",
                                        "plan",
                                        "请梳理项目结构、主要入口和测试方法。",
                                    ),
                                    (
                                        1,
                                        "审查变更",
                                        "review",
                                        "请检查当前变更，并按严重程度列出可验证的问题。",
                                    ),
                                    (2, "补充测试", "work", "为当前变更补充边界测试并运行验证。"),
                                ] {
                                    let _ = idx;
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new(label).color(MUTED))
                                                .min_size(vec2(102., 34.))
                                                .corner_radius(17.)
                                                .fill(PAPER)
                                                .stroke(Stroke::new(1_f32, BORDER)),
                                        )
                                        .clicked()
                                    {
                                        self.c.mode = mode.into();
                                        self.c.prompt = text.into();
                                    }
                                }
                            },
                        );
                    }
                });
            });
    }
}
impl eframe::App for Desktop<'_> {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let r = self.c.poll();
        self.c.record(r);
        let r = self.mirror(ctx);
        self.c.record(r);
        if self.launcher.open {
            self.launcher.screen(ctx, self.services, &mut self.c);
            if !self.launcher.open && self.services.owner.is_some() {
                self.filter.clear();
                self.notekey.clear();
                self.note.clear();
                self.job.clear();
                self.edit_title.clear();
                self.limit = Default::default();
                self.form = Form::default();
                self.confirm.clear();
            }
        } else {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::N)) {
                let r = self.c.switch(None);
                self.c.record(r);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.c.panel.clear();
            }
            if self.narrow(ctx) {
                self.sidebar = false;
            }
            if self.sidebar {
                self.rail(ctx);
            }
            self.bar(ctx);
            self.detail(ctx);
            self.chat(ctx);
        }
        let elapsed = self
            .first_frame
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_millis();
        if self.capture.is_some()
            && elapsed > 450
            && self.capture_started.is_none()
            && (self.c.panel.is_empty()
                || !self.c.panel_data.is_null()
                || !self.c.panel_error.is_empty()
                || elapsed > 3000)
        {
            self.capture_started = Some(Instant::now());
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let screenshot = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let egui::Event::Screenshot { image, .. } = e {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        if let Some(image) = screenshot
            && let Some(path) = self.capture.take()
        {
            if !has_desktop_glyphs(ctx) {
                *self.capture_err.lock().unwrap() =
                    Some("Chinese desktop glyphs unavailable".into());
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            let pixels: Vec<u8> = image.pixels.iter().flat_map(|v| v.to_array()).collect();
            if let Err(e) = image::save_buffer_with_format(
                path,
                &pixels,
                image.width() as u32,
                image.height() as u32,
                image::ColorType::Rgba8,
                image::ImageFormat::Png,
            ) {
                *self.capture_err.lock().unwrap() = Some(e.to_string());
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.close.is_some_and(|n| elapsed >= n as u128) && self.capture.is_none()
            || self.capture.is_some()
                && self
                    .capture_started
                    .is_some_and(|t| t.elapsed() > Duration::from_secs(15))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_millis(
            if self.c.live() || self.capture_started.is_some() || self.c.terminal.is_object() {
                110
            } else {
                260
            },
        ));
    }
}
pub fn launch(
    runtime: &tokio::runtime::Runtime,
    c: ResolvedConfig,
    close: Option<u32>,
    capture: Option<PathBuf>,
    view: String,
    web_link: bool,
) -> Result<()> {
    if let Some(path) = &capture {
        ensure!(
            !path.try_exists()?,
            "refusing to overwrite an existing screenshot"
        );
    }
    let client = Client::new(c, runtime.handle().clone())?;
    let mut services = setup::WindowServices {
        runtime: runtime.handle().clone(),
        current: client.app.clone(),
        owner: None,
        web: None,
    };
    if web_link {
        ensure!(view != "setup", "启动页不提供项目访问链接，请先选择项目");
        services.bridge()?.announce()?;
    }
    let capture_err = Arc::new(std::sync::Mutex::new(None));
    let mut desktop = Desktop {
        launcher: Default::default(),
        services: &mut services,
        c: client,
        sidebar: true,
        web_revision: 0,
        web_tick: Instant::now(),
        web_signature: Vec::new(),
        filter: String::new(),
        notekey: String::new(),
        note: String::new(),
        job: String::new(),
        edit_title: String::new(),
        form: Form::default(),
        limit: Default::default(),
        confirm: String::new(),
        composer_height: 0.,
        first_frame: None,
        capture_started: None,
        close,
        capture: capture.clone(),
        capture_err: capture_err.clone(),
    };
    if view == "setup" {
        ensure!(
            desktop.c.config["profile"].is_null() && desktop.c.config["local_model"].is_null(),
            "本机启动入口需要未指定配置方案的窗口"
        );
        desktop.launcher.start_screen(&desktop.c);
    } else if view != "chat" {
        desktop.show_panel(&view);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280., 820.])
            .with_min_inner_size([850., 570.]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "CodeAgent",
        options,
        Box::new(move |cc| {
            configure(&cc.egui_ctx);
            Ok(Box::new(desktop))
        }),
    );
    services.close()?;
    result.map_err(|e| anyhow::anyhow!("{e}"))?;
    if let Some(path) = capture {
        if let Some(msg) = capture_err.lock().unwrap().take() {
            anyhow::bail!("{msg}")
        }
        ensure!(path.is_file(), "native screenshot unavailable");
    }
    Ok(())
}
#[cfg(test)]
mod settings_tests {
    use super::*;
    #[test]
    fn desktop_labels_render_without_system_font_paths() {
        let ctx = egui::Context::default();
        configure(&ctx);
        let _ = ctx.run(Default::default(), |cx| assert!(has_desktop_glyphs(cx)));
    }

    #[test]
    fn editing_endpoint_does_not_save_unrelated_permissions() -> Result<()> {
        let state = json!({"global":{}});
        let mut form = Form::initial(&state);
        assert_eq!(form.changes(&state)?, json!({}));
        form.base = "http://127.0.0.1:4567/v1".into();
        assert_eq!(
            form.changes(&state)?,
            json!({"provider.base_url":form.base})
        );
        let state = json!({"global":{"features":{"memory":true,"auto_memory":true}}});
        let mut form = Form::initial(&state);
        form.memory = false;
        assert_eq!(
            form.changes(&state)?,
            json!({"features.memory":false,"features.auto_memory":false})
        );
        Ok(())
    }
}
