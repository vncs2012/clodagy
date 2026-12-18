#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[cfg(not(target_os = "linux"))]
compile_error!("Esta versão do Clodagy requer Linux.");
mod agents;
mod browser;
mod chat;
mod checkpoint;
mod comparison;
mod git;
mod integration;
mod issues;
mod machine;
mod markdown;
mod overlap;
mod palette;
mod persistent;
mod process;
mod pull_request;
mod recipe;
mod remote;
mod schedule;
mod session;
mod storage;
mod team;
mod telegram;
mod terminal;
mod ui;
mod validation_queue;
mod workspace;
mod worktree;

fn load_app_icon() -> image::ImageResult<image::RgbaImage> {
    app_icon_at(128)
}

fn app_icon_at(size: u32) -> image::ImageResult<image::RgbaImage> {
    Ok(image::load_from_memory_with_format(
        include_bytes!("../assets/clodagy.png"),
        image::ImageFormat::Png,
    )?
    .resize_exact(size, size, image::imageops::FilterType::Triangle)
    .into_rgba8())
}

fn main() -> eframe::Result {
    let arg = std::env::args_os().nth(1);
    if arg.as_deref() == Some(std::ffi::OsStr::new(persistent::PANE)) {
        match persistent::pane(std::env::args_os().nth(2)) {
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("Clodagy: {error}");
                std::process::exit(126);
            }
        }
    }
    if arg.as_deref() == Some(std::ffi::OsStr::new(validation_queue::RUN)) {
        match validation_queue::run(std::env::args_os().skip(2)) {
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("Clodagy: {error}");
                std::process::exit(if error.kind() == std::io::ErrorKind::NotFound {
                    127
                } else {
                    126
                });
            }
        }
    }
    if let Some(mode) = arg.as_deref().and_then(std::ffi::OsStr::to_str)
        && matches!(
            mode,
            process::HELPER | process::CHAT | process::PROBE | process::BROWSER
        )
    {
        match process::supervise(mode, std::env::args_os().skip(2)) {
            Ok(n) => std::process::exit(n),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(126)
            }
        }
    }
    if arg.as_deref() == Some(std::ffi::OsStr::new("--help")) {
        println!(
            "Clodagy {}\nUso: clodagy [--barra-do-sistema] [PASTA_DO_PROJETO]",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    let system_titlebar = arg.as_deref() == Some(std::ffi::OsStr::new("--barra-do-sistema"));
    let dir = if system_titlebar {
        std::env::args_os().nth(2)
    } else {
        arg
    };
    let icon = load_app_icon().map_err(|error| eframe::Error::AppCreation(Box::new(error)))?;
    let icon = std::sync::Arc::new(eframe::egui::IconData {
        width: icon.width(),
        height: icon.height(),
        rgba: icon.into_raw(),
    });
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1130., 740.])
            .with_min_inner_size([500., 430.])
            .with_app_id("clodagy")
            .with_icon(icon.clone())
            .with_decorations(system_titlebar),
        multisampling: 0,
        vsync: true,
        ..Default::default()
    };
    eframe::run_native(
        "Clodagy",
        options,
        Box::new(move |cc| {
            Ok(Box::new(ui::Desktop::new(
                cc,
                dir.map(Into::into),
                system_titlebar,
                &icon,
            )?))
        }),
    )
}
