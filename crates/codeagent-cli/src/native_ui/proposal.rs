//! A compact, selectable patch at the point where the user makes a decision.
use super::*;

pub(super) fn tool_trace(ui: &mut Ui, text: &str) {
    let Some((name, args)) = text.split_once(" · ") else {
        return quiet(ui, text);
    };
    let payload = serde_json::from_str::<Value>(args).ok();
    let target = payload.as_ref().and_then(|v| {
        ["path", "query", "name", "pattern"]
            .iter()
            .find_map(|k| v[*k].as_str())
    });
    let label = match name {
        "read_file" => "读取文件",
        "list_dir" => "查看目录",
        "search_files" => "搜索项目",
        "edit_file" => "编辑文件",
        "edit_files" => "批量编辑",
        "apply_patch" => "应用补丁",
        "verify" => "运行检查",
        other => other,
    };
    let title = match target {
        Some(s) => format!("{label}   {}", compact(s, 60)),
        None => label.to_string(),
    };
    ui.collapsing(RichText::new(title).size(13.).color(MUTED), |ui| {
        quiet(ui, text);
    });
}

fn verb(file: &Value) -> &'static str {
    if file["before"].is_null() {
        "新建"
    } else if file["after"].is_null() {
        "删除"
    } else {
        "修改"
    }
}

fn changes(ui: &mut Ui, file: &Value) {
    let Some(diff) = file["unified"].as_str().filter(|s| !s.is_empty()) else {
        ui.colored_label(ALERT, "没有可显示的文本差异，请先核对完整操作");
        return;
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        let mut visible = 0;
        for (n, line) in diff.lines().enumerate() {
            // Only skip the two synthetic header lines. Source text can start with +++ or ---.
            if (n == 0 && line.starts_with("--- ")) || (n == 1 && line.starts_with("+++ ")) {
                continue;
            }
            if visible >= 160 {
                quiet(ui, "此处只展示前 160 行，展开下方查看完整操作");
                break;
            }
            let (fg, bg) = match line.as_bytes().first() {
                Some(b'+') => (
                    Color32::from_rgb(19, 96, 61),
                    Color32::from_rgb(219, 242, 228),
                ),
                Some(b'-') => (
                    Color32::from_rgb(148, 43, 41),
                    Color32::from_rgb(255, 231, 228),
                ),
                Some(b'@') => (MUTED, RAIL),
                _ => (INK, PAPER),
            };
            panel(bg, 2).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(RichText::new(line).monospace().size(13.).color(fg)).wrap(),
                );
            });
            visible += 1;
        }
    });
}

pub(super) fn present(ui: &mut Ui, pending: &Value) {
    let data = &pending["data"];
    let files = data["proposed"].as_array().filter(|f| !f.is_empty());
    let key = ui.make_persistent_id(("full-operation", val(&pending["id"])));
    let mut full = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    if let Some(files) = files {
        ui.horizontal(|ui| {
            let label = if let [one] = &files[..] {
                format!(
                    "允许{} {}？",
                    verb(one),
                    compact(
                        val(&one["path"]),
                        ((ui.available_width() - 180.) / 15.).clamp(6., 75.) as usize
                    )
                )
            } else {
                format!("允许变更这 {} 个文件？", files.len())
            };
            ui.strong(label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button(if full { "查看差异" } else { "完整参数" })
                    .clicked()
                {
                    full = !full;
                    ui.data_mut(|d| d.insert_temp(key, full));
                }
            });
        });
    } else {
        ui.strong(if pending["kind"] == "approval" {
            "允许此次操作？"
        } else {
            "需要你的回答"
        });
    }
    ScrollArea::vertical()
        .id_salt(("action", val(&pending["id"]), full))
        .auto_shrink([false, true])
        .max_height((ui.ctx().content_rect().height() * 0.25).clamp(140., 242.))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(files) = files.filter(|_| !full) {
                for file in files {
                    if files.len() > 1 {
                        ui.strong(format!("{}  {}", verb(file), val(&file["path"])));
                    }
                    changes(ui, file);
                }
            } else {
                ui.monospace(serde_json::to_string_pretty(data).unwrap_or_default());
            }
        });
}
