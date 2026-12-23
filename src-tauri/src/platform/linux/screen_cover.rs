//! The Linux adapter of `ScreenCover`. A program that captures the screen gets its pictures from the desktop through
//! PipeWire, and PipeWire tells every program of the person who is joined to whom: a stream of pictures of the desktop
//! that reaches another program is a capture. No permission is needed, and a capture of ours is known by its name.
//! A still picture taken by the desktop itself does not show here.

use super::screencast;
use crate::platform::{screen_cover::Report, Code, Cover, ScreenCover, Watching};
use pipewire::{self as pw, core::PW_ID_CORE, spa::utils::dict::DictRef, types::ObjectType};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    thread,
};

const FAILED: Code = "workerUnavailable";

pub fn adapter() -> Arc<dyn ScreenCover> {
    Arc::new(Desktop)
}

struct Desktop;

impl ScreenCover for Desktop {
    fn watch(&self, mut report: Report) -> Result<Box<dyn Watching>, Code> {
        let (quit, asked) = pw::channel::channel();
        let runner = thread::Builder::new()
            .name("screen-cover".into())
            .spawn(move || {
                if let Err(error) = run(asked, &mut report) {
                    eprintln!("lazy-worker: no signal of a capture: {error}");
                }
                report(None);
            })
            .map_err(|_| FAILED)?;
        Ok(Box::new(Watch { quit, runner: Some(runner) }))
    }
}

struct Watch {
    quit: pw::channel::Sender<()>,
    runner: Option<thread::JoinHandle<()>>,
}

impl Watching for Watch {}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.quit.send(());
        if let Some(runner) = self.runner.take() {
            let _ = runner.join();
        }
    }
}

fn run(quit: pw::channel::Receiver<()>, report: &mut Report) -> Result<(), pw::Error> {
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main, None)?;
    let core = context.connect_rc(None)?;
    let registry = core.get_registry_rc()?;
    let over = Rc::new(RefCell::new(false));
    let _quit = quit.attach(main.loop_(), {
        let over = over.clone();
        move |()| *over.borrow_mut() = true
    });
    let _core = core
        .add_listener_local()
        .error({
            let over = over.clone();
            // Only a broken connection ends it: the server also answers here about things that are gone.
            move |id, _, code, _| {
                if id == PW_ID_CORE && code == -libc::EPIPE {
                    *over.borrow_mut() = true;
                }
            }
        })
        .register();
    let joined = Rc::new(RefCell::new(Joined::default()));
    let _registry = registry
        .add_listener_local()
        .global({
            let joined = joined.clone();
            move |global| {
                let Some(properties) = global.props else { return };
                match global.type_ {
                    ObjectType::Node => joined.borrow_mut().node(global.id, properties),
                    ObjectType::Link => joined.borrow_mut().link(global.id, properties),
                    _ => {}
                }
            }
        })
        .global_remove({
            let joined = joined.clone();
            move |id| joined.borrow_mut().gone(id)
        })
        .register();
    let mut told = false;
    while !*over.borrow() {
        main.loop_().iterate(pw::loop_::Timeout::Infinite);
        let captured = joined.borrow().captured();
        if captured != told {
            told = captured;
            report(Some(if captured { Cover::Covered } else { Cover::Clear }));
        }
    }
    Ok(())
}

/// The pictures that programs give, our own streams, and which node is joined to which.
#[derive(Default)]
struct Joined {
    screens: HashSet<u32>,
    ours: HashSet<u32>,
    links: HashMap<u32, (u32, u32)>,
}

impl Joined {
    fn node(&mut self, id: u32, properties: &DictRef) {
        // A camera is a `Video/Source`: only what a program shows is a stream.
        if properties.get("media.class") == Some("Stream/Output/Video") {
            self.screens.insert(id);
        }
        if properties.get("node.name") == Some(screencast::NAME) {
            self.ours.insert(id);
        }
    }

    fn link(&mut self, id: u32, properties: &DictRef) {
        let end = |key| properties.get(key)?.parse().ok();
        if let (Some(from), Some(to)) = (end("link.output.node"), end("link.input.node")) {
            self.links.insert(id, (from, to));
        }
    }

    fn gone(&mut self, id: u32) {
        self.screens.remove(&id);
        self.ours.remove(&id);
        self.links.remove(&id);
    }

    fn captured(&self) -> bool {
        self.links.values().any(|(from, to)| self.screens.contains(from) && !self.ours.contains(to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipewire::properties::properties;

    #[test]
    fn a_screen_that_reaches_another_program_is_a_capture() {
        let mut joined = Joined::default();
        joined.node(71, properties! { "media.class" => "Stream/Output/Video", "node.name" => "gnome-shell" }.dict());
        joined.node(79, properties! { "media.class" => "Stream/Input/Video", "node.name" => "firefox" }.dict());
        assert!(!joined.captured(), "nobody takes it yet");
        joined.link(80, properties! { "link.output.node" => "71", "link.input.node" => "79" }.dict());
        assert!(joined.captured());
        joined.gone(80);
        assert!(!joined.captured());
    }

    #[test]
    fn a_capture_of_ours_and_a_camera_are_none() {
        let mut joined = Joined::default();
        joined.node(1, properties! { "media.class" => "Stream/Output/Video" }.dict());
        joined.node(2, properties! { "media.class" => "Stream/Input/Video", "node.name" => screencast::NAME }.dict());
        joined.node(3, properties! { "media.class" => "Video/Source" }.dict());
        joined.node(4, properties! { "media.class" => "Stream/Input/Video", "node.name" => "zoom" }.dict());
        joined.link(5, properties! { "link.output.node" => "1", "link.input.node" => "2" }.dict());
        joined.link(6, properties! { "link.output.node" => "3", "link.input.node" => "4" }.dict());
        assert!(!joined.captured());
        joined.link(7, properties! { "link.output.node" => "1", "link.input.node" => "4" }.dict());
        assert!(joined.captured(), "another program at the same time");
    }
}
