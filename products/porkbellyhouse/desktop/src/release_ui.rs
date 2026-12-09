use crate::{
    product::*,
    release_update::{self, Asset},
    ProductUpdate, Workbench,
};
use semver::Version;
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::mpsc,
    thread,
    time::Duration,
};
enum Event {
    Checked(std::io::Result<Option<Asset>>),
    Downloaded(std::io::Result<()>),
}
pub fn wire(ui: &Workbench) -> (Timer, Rc<Cell<bool>>) {
    let view = ui.global::<ProductUpdate>();
    view.set_version(env!("CARGO_PKG_VERSION").into());
    let root = std::env::current_exe()
        .ok()
        .and_then(|p| root_for_runtime(p.parent()?).map(PathBuf::from));
    let installed = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    let check_on_launch = root.is_some()
        && std::env::var_os("OPENHOUSE_NO_UPDATE_CHECK").is_none()
        && !std::env::args_os().any(|arg| arg == "--demo");
    // Recover the pending restart if the window closes after switching the active version.
    if root
        .as_deref()
        .and_then(|r| active_version(r).ok())
        .is_some_and(|v| v > installed)
    {
        view.set_phase("ready".into());
    }
    let (sender, receiver) = mpsc::channel();
    let offer = Rc::new(RefCell::new(None::<Asset>));
    let restart = Rc::new(Cell::new(false));
    let requested = restart.clone();
    let weak = ui.as_weak();
    let available = offer.clone();
    view.on_act(move || {
        let Some(ui) = weak.upgrade() else { return };
        let g = ui.global::<ProductUpdate>();
        let send = sender.clone();
        let ver = installed.clone();
        match g.get_phase().as_str() {
            "available" => {
                let Some(root) = root.clone() else {
                    g.set_phase("portable".into());
                    return;
                };
                let Some(asset) = available.borrow().clone() else {
                    return;
                };
                g.set_phase("downloading".into());
                thread::spawn(move || {
                    let _ = send.send(Event::Downloaded(release_update::download(
                        &root, &ver, &asset,
                    )));
                });
            }
            "ready" => {
                if ui.get_release_restart_busy() {
                    return;
                }
                requested.set(true);
                let _ = slint::quit_event_loop();
            }
            "checking" | "downloading" => (),
            _ => {
                g.set_phase("checking".into());
                thread::spawn(move || {
                    let _ = send.send(Event::Checked(release_update::check(&ver)));
                });
            }
        }
    });
    if check_on_launch && view.get_phase().is_empty() {
        view.invoke_act();
    }
    let timer = Timer::default();
    let weak = ui.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_millis(180), move || {
        let Some(ui) = weak.upgrade() else { return };
        let g = ui.global::<ProductUpdate>();
        while let Ok(event) = receiver.try_recv() {
            match event {
                Event::Checked(Ok(Some(asset))) => {
                    g.set_latest(asset.version.to_string().into());
                    *offer.borrow_mut() = Some(asset);
                    g.set_phase("available".into());
                }
                Event::Checked(Ok(None)) => g.set_phase("current".into()),
                Event::Downloaded(Ok(())) => g.set_phase("ready".into()),
                Event::Checked(Err(error)) | Event::Downloaded(Err(error)) => {
                    let language = crate::language::Language::SUPPORTED
                        .get(ui.get_language_index() as usize)
                        .copied()
                        .unwrap_or_default();
                    g.set_error(language.text(&error.to_string()).into());
                    g.set_phase("error".into());
                }
            }
        }
    });
    (timer, restart)
}
