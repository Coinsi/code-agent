//! Windows native read-only project viewer. The view model is shared with the headless entry point.
use anyhow::Result;
use codeagent_config::ResolvedConfig;
use serde_json::{Value, json};
pub fn model(c: &ResolvedConfig) -> Result<Value> {
    let sessions = codeagent_engine::session_ops::query(c, "", false, 0, 100)?;
    let diff = codeagent_engine::review::diff(c).unwrap_or_else(|e| e.to_string());
    let files = codeagent_engine::workspace::execute(c, "list_dir", &json!({"limit":100}))
        .unwrap_or_else(|e| e.to_string());
    Ok(
        json!({"sessions":sessions,"changes":diff,"files":files,"settings":{"provider":c.config.provider.model,"workspace":c.cwd,"permissions":c.config.tools.execution}}),
    )
}
#[cfg(windows)]
pub fn show(v: Value, close_after: Option<u32>) -> Result<()> {
    use std::{
        cell::RefCell,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    };
    struct View {
        tabs: Vec<Vec<u16>>,
        text: HWND,
    }
    thread_local! {static VIEW: RefCell<Option<View>>=const{RefCell::new(None)};}
    fn wide(s: &str) -> Vec<u16> {
        s.replace('\0', "")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    }
    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // All HWNDs are owned by this UI thread until WM_DESTROY.
        unsafe {
            match msg {
                WM_COMMAND => {
                    let id = w & 0xffff;
                    if (1..=4).contains(&id) {
                        VIEW.with_borrow(|v| {
                            if let Some(v) = v {
                                SetWindowTextW(v.text, v.tabs[id - 1].as_ptr());
                            }
                        });
                    }
                    0
                }
                WM_SIZE => {
                    VIEW.with_borrow(|v| {
                        if let Some(v) = v {
                            MoveWindow(
                                v.text,
                                8,
                                50,
                                ((l as u32 & 0xffff) as i32 - 16).max(40),
                                (((l as u32 >> 16) & 0xffff) as i32 - 58).max(40),
                                1,
                            );
                        }
                    });
                    0
                }
                WM_CLOSE | WM_TIMER => {
                    DestroyWindow(hwnd);
                    0
                }
                WM_DESTROY => {
                    PostQuitMessage(0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, w, l),
            }
        }
    }
    let class = wide("CodeAgentProjectDesktop");
    let title = wide("CodeAgent");
    let sections = ["sessions", "changes", "files", "settings"];
    let tabs = sections
        .iter()
        .map(|k| {
            wide(
                &v[k]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| serde_json::to_string_pretty(&v[k]).unwrap_or_default())
                    .replace('\n', "\r\n"),
            )
        })
        .collect::<Vec<_>>();
    // Strings passed to CreateWindowExW are copied by Windows; class remains live until the loop exits.
    unsafe {
        let h = GetModuleHandleW(null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.hInstance = h;
        wc.lpszClassName = class.as_ptr();
        wc.lpfnWndProc = Some(proc);
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.hbrBackground = 6usize as _;
        anyhow::ensure!(
            RegisterClassW(&wc) != 0,
            "desktop class registration failed"
        );
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            830,
            560,
            null_mut(),
            null_mut(),
            h,
            null(),
        );
        anyhow::ensure!(!hwnd.is_null(), "desktop window unavailable");
        for (i, s) in ["Sessions", "Changes", "Files", "Settings"]
            .iter()
            .enumerate()
        {
            CreateWindowExW(
                0,
                wide("BUTTON").as_ptr(),
                wide(s).as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                8 + i as i32 * 108,
                9,
                100,
                30,
                hwnd,
                (i + 1) as _,
                h,
                null(),
            );
        }
        let text = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            wide("EDIT").as_ptr(),
            tabs[0].as_ptr(),
            WS_CHILD
                | WS_VISIBLE
                | WS_VSCROLL
                | WS_HSCROLL
                | ES_MULTILINE as u32
                | ES_READONLY as u32
                | ES_AUTOVSCROLL as u32,
            8,
            50,
            780,
            440,
            hwnd,
            null_mut(),
            h,
            null(),
        );
        anyhow::ensure!(!text.is_null(), "desktop content unavailable");
        VIEW.with_borrow_mut(|view| *view = Some(View { tabs, text }));
        if let Some(ms) = close_after {
            SetTimer(hwnd, 1, ms.max(50), None);
        }
        if close_after.is_none() {
            ShowWindow(hwnd, SW_SHOW);
        }
        let mut message: MSG = std::mem::zeroed();
        loop {
            let status = GetMessageW(&mut message, null_mut(), 0, 0);
            if status == 0 {
                break;
            }
            anyhow::ensure!(status > 0, "desktop event loop error");
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        VIEW.with_borrow_mut(|v| *v = None);
        UnregisterClassW(class.as_ptr(), h);
    }
    Ok(())
}
#[cfg(not(windows))]
pub fn show(_: Value, _: Option<u32>) -> Result<()> {
    anyhow::bail!("native desktop available on Windows; use --snapshot for a portable view")
}
