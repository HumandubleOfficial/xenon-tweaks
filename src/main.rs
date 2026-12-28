#![cfg_attr(not(test), windows_subsystem = "windows")]
mod background;
mod bench;
mod bloat;
mod board;
mod chart;
mod deep;
mod edge;
mod engine;
mod health;
mod ini;
mod logo;
mod net;
mod nvidia;
mod startup;
mod sys;
mod theme;
mod tweaks;
mod ui;
mod update;
mod window;

/// The elevated copy: write the given settings, report by exit code, show nothing.
fn write_machine_settings(file: Option<String>, user: Option<String>) -> bool {
    if !user.is_some_and(|sid| engine::act_for(&sid)) {
        return false;
    }
    let env = engine::Env::system();
    let changes: Option<Vec<engine::Change>> =
        file.and_then(|f| std::fs::read(f).ok()).and_then(|json| serde_json::from_slice(&json).ok());
    let reader = engine::Reader::new(&env);
    let catalog = tweaks::catalog(&sys::Hardware::detect(), &reader);
    let mut allowed: Vec<_> = catalog.iter().flat_map(|t| t.targets().cloned()).collect();
    allowed.extend(startup::list(&reader).into_iter().map(|i| i.target));
    changes.is_some_and(|c| engine::write_elevated(&c, &allowed).is_empty())
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let done = match args.next().as_deref() {
        Some(sys::ELEVATED_FLAG) => Some(write_machine_settings(args.next(), args.next())),
        Some(edge::REMOVE_FLAG) => Some(edge::uninstall().is_ok()),
        Some(bench::CAPTURE_FLAG) => Some(args.next().is_some_and(|dir| bench::capture_to_disk(dir.as_ref()))),
        _ => None,
    };
    if let Some(ok) = done {
        std::process::exit(if ok { 0 } else { 1 });
    }
    window::run()
}
