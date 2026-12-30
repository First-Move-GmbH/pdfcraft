//! What the sealed Snoopi build does differently (SNOOPI.md): nothing is kept in the browser,
//! nothing opens a window, and the editor runs only inside its host page.

use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use craft::settings::{Location, OpenOptions, Probe, SettingsFiles};
use eframe::wasm_bindgen::closure::Closure;
use eframe::wasm_bindgen::{JsCast as _, JsValue};
use pdfcraft_ui_egui::settings::Store;
use pdfcraft_ui_egui::units::Unit;
use pdfcraft_ui_egui::{PdfCraftApp, SaveTarget};

/// Blocks `window.open` for every caller (the app, eframe and the framework all open links with
/// it; `null` is what a blocked popup answers), and without a host shows a notice instead of the
/// editor. Returns whether to start the app.
pub fn seal(hosted: bool) -> bool {
    let blocked = Closure::<dyn Fn() -> JsValue>::new(|| JsValue::NULL).into_js_value();
    let window = web_sys::window();
    let sealed = window.as_ref().is_some_and(|w| js_sys::Reflect::set(w, &"open".into(), blocked.unchecked_ref()).unwrap_or(false));
    if !sealed {
        eframe::web_sys::console::error_1(&"PdfCraft: couldn't block window.open".into());
    }
    if (!hosted || !sealed)
        && let Some(body) = window.and_then(|w| w.document()).and_then(|d| d.body())
    {
        body.set_text_content(Some("Dieser Editor kann nur innerhalb von Snoopi verwendet werden."));
    }
    hosted && sealed
}

/// Hears `pdfcraft:request-save` from the same-origin parent (the host's own Save button). The
/// flag it returns is set for each request; the next frame saves as File › Save does, which posts
/// `pdfcraft:save`.
pub fn listen_for_save_requests(ctx: eframe::egui::Context) -> Rc<Cell<bool>> {
    let requested = Rc::new(Cell::new(false));
    let Some(window) = web_sys::window() else { return requested };
    let Some(parent) = window.parent().ok().flatten() else { return requested };
    let Ok(origin) = window.location().origin() else { return requested };
    let flag = requested.clone();
    let listener = Closure::<dyn Fn(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
        // The same check as `craft-web-host` makes for `open`: this origin, and the parent itself.
        if event.origin() != origin || !event.source().is_some_and(|sender| js_sys::Object::is(&sender, &parent)) {
            return;
        }
        let kind = js_sys::Reflect::get(&event.data(), &"type".into()).ok().and_then(|kind| kind.as_string());
        if kind.as_deref() == Some("pdfcraft:request-save") {
            flag.set(true);
            ctx.request_repaint();
        }
    })
    .into_js_value();
    if let Err(e) = window.add_event_listener_with_callback("message", listener.unchecked_ref()) {
        eframe::web_sys::console::error_2(&"PdfCraft: couldn't listen for save requests".into(), &e);
    }
    requested
}

/// Posts `{type: kind, key: value}` to the same-origin parent.
pub fn post_to_parent(kind: &str, key: &str, value: bool) {
    let Some(window) = web_sys::window() else { return };
    let message = js_sys::Object::new();
    let filled =
        js_sys::Reflect::set(&message, &"type".into(), &kind.into()).is_ok() && js_sys::Reflect::set(&message, &key.into(), &value.into()).is_ok();
    let sent = match (filled, window.parent(), window.location().origin()) {
        (true, Ok(Some(parent)), Ok(origin)) => parent.post_message(&message, &origin).is_ok(),
        _ => false,
    };
    if !sent {
        eframe::web_sys::console::warn_1(&format!("PdfCraft: couldn't post {kind} to the host").into());
    }
}

/// F6 and Shift+F6 leave the editor, which otherwise keeps the keyboard (it takes Tab itself):
/// the host is told which way to go and the focus is let go. PdfCraft has no F6 of its own.
pub fn leave_on_f6() {
    let Some(window) = web_sys::window() else { return };
    let listener = Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(|event: web_sys::KeyboardEvent| {
        if event.key() != "F6" || event.ctrl_key() || event.alt_key() || event.meta_key() {
            return;
        }
        event.prevent_default();
        event.stop_propagation();
        if let Some(focused) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.active_element())
            && let Ok(focused) = focused.dyn_into::<web_sys::HtmlElement>()
            && let Err(e) = focused.blur()
        {
            eframe::web_sys::console::warn_2(&"PdfCraft: couldn't release the focus".into(), &e);
        }
        post_to_parent("pdfcraft:focus-out", "backwards", event.shift_key());
    })
    .into_js_value();
    // Capture: before eframe's own listeners see the key.
    if let Err(e) = window.add_event_listener_with_callback_and_bool("keydown", listener.unchecked_ref(), true) {
        eframe::web_sys::console::error_2(&"PdfCraft: couldn't listen for F6".into(), &e);
    }
}

/// PdfCraft, plus what the host asks for between frames.
pub struct Shell {
    app: PdfCraftApp,
    save_requested: Rc<Cell<bool>>,
    /// The unsaved-changes state last told to the host.
    host_dirty: Rc<Cell<bool>>,
}

impl Shell {
    pub fn new(app: PdfCraftApp, ctx: eframe::egui::Context, host_dirty: Rc<Cell<bool>>) -> Self {
        leave_on_f6();
        Self { app, save_requested: listen_for_save_requests(ctx), host_dirty }
    }
}

impl eframe::App for Shell {
    fn raw_input_hook(&mut self, ctx: &eframe::egui::Context, raw: &mut eframe::egui::RawInput) {
        self.app.raw_input_hook(ctx, raw);
    }

    fn logic(&mut self, ctx: &eframe::egui::Context, frame: &mut eframe::Frame) {
        let saved = self.save_requested.replace(false) && self.app.save_active(ctx, SaveTarget::InPlace);
        self.app.logic(ctx, frame);
        // The bridge reports only changes, so a save of an unchanged document would answer with no state.
        if saved && !self.host_dirty.get() {
            post_to_parent("pdfcraft:dirty", "dirty", false);
        }
    }

    fn ui(&mut self, ui: &mut eframe::egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::App::save(&mut self.app, storage);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.app.on_exit(gl);
    }
}

/// The settings store is never asked to touch these: there is no file to read or write.
struct NoFiles;

impl SettingsFiles for NoFiles {
    fn read_bytes(&self, _: &Path) -> io::Result<Option<Vec<u8>>> {
        Ok(None)
    }
    fn write(&self, _: &Path, _: &str) -> io::Result<()> {
        Ok(())
    }
    fn move_aside(&self, path: &Path) -> io::Result<PathBuf> {
        Ok(path.to_path_buf())
    }
    fn write_backup(&self, _: &Path, _: &str) -> io::Result<()> {
        Ok(())
    }
    fn check_writable(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
}

/// The settings, in memory, with German and centimetres until the user picks otherwise.
pub fn settings() -> Store {
    // Written out in full: `OpenOptions::new` would build the browser storage backend and link it in.
    let options =
        OpenOptions { location: Location::Memory, legacy: Vec::new(), debounce: Duration::ZERO, probe: Probe::default(), files: Arc::new(NoFiles) };
    let (mut store, _) = Store::open_with(options);
    store.update(|settings| {
        settings.behavior.language = Some("de".into());
        settings.behavior.units = Some(Unit::Centimetres);
    });
    store
}
