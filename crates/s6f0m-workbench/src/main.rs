//! S6F0M Workbench — 100% Pure Rust native desktop app (eframe + egui + glow OpenGL 3D).
//! Zero HTML, zero CSS, zero JavaScript, zero WebView.

mod app;
mod backend;
mod data;
mod editor;
mod theme;
mod xiao3d;

use std::env;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        std::process::exit(backend::self_test());
    }
    if args.iter().any(|a| a == "--boards") {
        let out = serde_json::to_string_pretty(&backend::boards_json(&backend::list_boards()))
            .unwrap_or_else(|_| "{}".into());
        println!("{out}");
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--flash") {
        let Some(file) = args.get(pos + 1).map(PathBuf::from) else {
            eprintln!("usage: s6f0m-workbench --flash <file.uf2>");
            std::process::exit(2);
        };
        match backend::flash_uf2_file(&file) {
            Ok((bytes, mount)) => println!("{}", serde_json::json!({ "file": file.to_string_lossy(), "mount": mount, "bytes": bytes })),
            Err(e) => {
                println!("{}", serde_json::json!({ "error": e }));
                std::process::exit(1);
            }
        }
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--touch") {
        let path = args.get(pos + 1).cloned().unwrap_or_else(|| "/dev/ttyACM0".into());
        match backend::wipe_touch(&path) {
            Ok(msg) => println!("{}", serde_json::json!({ "ok": true, "message": msg })),
            Err(msg) => {
                println!("{}", serde_json::json!({ "ok": false, "message": msg }));
                std::process::exit(1);
            }
        }
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--serial-listen") {
        let port = args.get(pos + 1).cloned().unwrap_or_else(|| "/dev/ttyACM0".into());
        let ms: u64 = args.get(pos + 2).and_then(|s| s.parse().ok()).unwrap_or(2000);
        let mut st = backend::HostState::new(backend::config_dir(), None, "serial".into());
        match backend::serial_connect(&mut st, &port, 115200) {
            Ok(()) => {
                let start = Instant::now();
                while start.elapsed().as_millis() < ms as u128 {
                    let (connected, lines) = backend::serial_poll(&mut st);
                    for l in lines {
                        println!("{l}");
                    }
                    if !connected {
                        break;
                    }
                    thread::sleep(Duration::from_millis(25));
                }
                backend::serial_disconnect(&mut st);
            }
            Err(e) => {
                eprintln!("serial_connect failed: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    // Single instance: wake existing window instead of spawning duplicates.
    let raise_flag = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    let instance_sock = if env::var_os("S6F0M_MULTI").is_some() {
        None
    } else {
        let path = backend::instance_socket();
        if let Ok(mut s) = UnixStream::connect(&path) {
            let _ = s.set_write_timeout(Some(Duration::from_millis(400)));
            let _ = s.write_all(b"raise\n");
            return;
        }
        let _ = std::fs::remove_file(&path);
        if let Ok(listener) = UnixListener::bind(&path) {
            let flag = raise_flag.clone();
            thread::spawn(move || {
                for conn in listener.incoming().flatten() {
                    let mut buf = [0u8; 32];
                    let mut c = conn;
                    let _ = c.set_read_timeout(Some(Duration::from_millis(200)));
                    if c.read(&mut buf).is_ok() {
                        flag.store(true, Ordering::SeqCst);
                    }
                }
            });
            Some(path)
        } else {
            None
        }
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("S6F0M Workbench · XIAO RP2040 (Pure Rust)")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([960.0, 620.0]);
    if let Some(icon) = theme::load_window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let initial_tab = env::var("S6F0M_TAB").ok();
    let native_opts = eframe::NativeOptions {
        viewport,
        depth_buffer: 24,
        ..Default::default()
    };

    let res = eframe::run_native(
        "S6F0M Workbench",
        native_opts,
        Box::new(move |cc| Ok(Box::new(app::WorkbenchApp::new(cc, raise_flag, initial_tab)))),
    );

    #[cfg(unix)]
    if let Some(path) = instance_sock {
        let _ = std::fs::remove_file(path);
    }

    if let Err(e) = res {
        eprintln!("S6F0M Workbench failed to start: {e}");
        std::process::exit(1);
    }
}
