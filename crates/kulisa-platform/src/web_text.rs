//! Web text entry. A canvas gets key presses, not text: soft keyboards, accents typed with two
//! keys, Japanese and Chinese, emoji pickers and paste all need a focused input element. So
//! while a script wants text a hidden `<input>` takes the focus. Its text is queued here for the
//! runtime to pass on, and keys that are not text go on to the canvas.
//!
//! The input always holds one zero-width space, so Backspace has something to delete and shows
//! up as an input event even on keyboards that send no key event for it.

use std::cell::RefCell;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::{Event, HtmlElement, HtmlInputElement, InputEvent, KeyboardEvent, KeyboardEventInit};

/// What the hidden input saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextEvent {
    /// Typed, composed or pasted text.
    Text(String),
    /// Text still being composed; empty when that ends.
    Preedit(String),
    /// A key by the engine's name ("backspace" or "enter").
    Key(&'static str),
}

const SENTINEL: &str = "\u{200b}";

thread_local! {
    static QUEUE: RefCell<Vec<TextEvent>> = const { RefCell::new(Vec::new()) };
    static INPUT: RefCell<Option<HtmlInputElement>> = const { RefCell::new(None) };
}

fn push(e: TextEvent) {
    QUEUE.with(|q| q.borrow_mut().push(e));
}

fn canvas() -> Option<HtmlElement> {
    web_sys::window()?.document()?.query_selector("canvas").ok()??.dyn_into().ok()
}

fn on_input(input: &HtmlInputElement, e: &InputEvent) {
    let (value, kind) = (input.value(), e.input_type());
    let text = value.replace(SENTINEL, "");
    if kind == "insertLineBreak" || kind == "insertParagraph" {
        push(TextEvent::Key("enter"));
    } else if value.is_empty() && kind.starts_with("delete") {
        // Backspace went past what the input holds, into the text the game has.
        push(TextEvent::Key("backspace"));
    } else if e.is_composing() {
        return push(TextEvent::Preedit(text));
    } else if !text.is_empty() {
        push(TextEvent::Text(text));
    }
    input.set_value(SENTINEL);
}

/// Composing ended: the text so far is final.
fn on_commit(input: &HtmlInputElement) {
    let text = input.value().replace(SENTINEL, "");
    push(TextEvent::Preedit(String::new()));
    if !text.is_empty() {
        push(TextEvent::Text(text));
    }
    input.set_value(SENTINEL);
}

/// Hands keys that are not text to the canvas, as if pressed there, and keeps the browser from
/// acting on them (Tab would leave the game, arrows would move past the zero-width space).
fn on_key(e: &KeyboardEvent) {
    let key = e.key();
    // 229: an input method has the key. Browsers do not all report `isComposing` in time.
    if e.is_composing() || e.key_code() == 229 {
        return;
    }
    // Backspace comes as an input event. Letters come as text, but one that was pressed before
    // the input took the focus is still released.
    let text = key.chars().count() == 1 && e.type_() == "keydown";
    if text || matches!(key.as_str(), "Backspace" | "Dead" | "Process" | "Unidentified") {
        return;
    }
    let init = KeyboardEventInit::new();
    init.set_key(&key);
    init.set_code(&e.code());
    init.set_location(e.location());
    init.set_repeat(e.repeat());
    init.set_shift_key(e.shift_key());
    init.set_ctrl_key(e.ctrl_key());
    init.set_alt_key(e.alt_key());
    init.set_meta_key(e.meta_key());
    if let Some(canvas) = canvas()
        && let Ok(copy) = KeyboardEvent::new_with_keyboard_event_init_dict(&e.type_(), &init)
    {
        e.prevent_default();
        let _ = canvas.dispatch_event(&copy);
    }
}

fn create() -> Option<HtmlInputElement> {
    let doc = web_sys::window()?.document()?;
    let input: HtmlInputElement = doc.create_element("input").ok()?.dyn_into().ok()?;
    input.set_id("kulisa-text-input");
    input.set_type("text");
    for (k, v) in [
        ("autocapitalize", "off"),
        ("autocomplete", "off"),
        ("autocorrect", "off"),
        ("spellcheck", "false"),
        ("enterkeyhint", "done"),
        // Tabbing into the page lands on the canvas.
        ("tabindex", "-1"),
        // Out of sight, but not display:none (that cannot take focus). 16px keeps iOS from
        // zooming the page when the field takes focus.
        (
            "style",
            "position:fixed;left:0;bottom:0;width:1px;height:1px;opacity:0;border:0;padding:0;\
             font-size:16px;caret-color:transparent;pointer-events:none",
        ),
    ] {
        input.set_attribute(k, v).ok()?;
    }
    input.set_value(SENTINEL);
    doc.body()?.append_child(&input).ok()?;

    let listen = |name: &str, f: Box<dyn FnMut(Event)>| {
        let f = Closure::<dyn FnMut(Event)>::wrap(f);
        let _ = input.add_event_listener_with_callback(name, f.as_ref().unchecked_ref());
        f.forget();
    };
    let el = input.clone();
    listen("input", Box::new(move |e| on_input(&el, e.unchecked_ref())));
    let el = input.clone();
    listen("compositionend", Box::new(move |_| on_commit(&el)));
    listen("keydown", Box::new(|e| on_key(e.unchecked_ref())));
    listen("keyup", Box::new(|e| on_key(e.unchecked_ref())));
    Some(input)
}

/// Gives the hidden input the focus (showing the soft keyboard on touch devices, where browsers
/// allow it only while handling a user gesture) or takes it away. `at` is where the field is
/// (left, bottom, in device pixels), so an input method's window opens by it.
pub fn web_text_focus(on: bool, at: Option<(f32, f32)>) {
    INPUT.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() && on {
            *slot = create();
        }
        let Some(input) = slot.as_ref() else { return };
        let Some(window) = web_sys::window() else { return };
        if let Some((x, y)) = at {
            let px = |v: f32| format!("{}px", f64::from(v) / window.device_pixel_ratio());
            let _ = input.style().set_property("left", &px(x));
            let _ = input.style().set_property("top", &px(y));
        }
        let focused = window.document().and_then(|d| d.active_element()).is_some_and(|e| e == ***input);
        if on && !focused {
            input.set_value(SENTINEL);
            let _ = input.focus();
        } else if !on {
            let _ = input.blur();
            // The canvas gets key events again.
            if let Some(canvas) = canvas() {
                let _ = canvas.focus();
            }
        }
    });
}

/// Everything the hidden input saw since the last call.
pub fn web_text_events() -> Vec<TextEvent> {
    QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/// How much of the page the on-screen keyboard covers, in device pixels: the layout viewport
/// minus the visual viewport (which the keyboard shrinks on iOS and on Android when the page
/// does not resize).
pub fn web_keyboard_inset() -> f32 {
    let Some(window) = web_sys::window() else { return 0.0 };
    let Some(vv) = window.visual_viewport() else { return 0.0 };
    let inner = window.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
    let covered = (inner - vv.height() - vv.offset_top()).max(0.0);
    // Small differences are browser chrome (address bars), not a keyboard.
    if covered < 80.0 { 0.0 } else { (covered * window.device_pixel_ratio()) as f32 }
}
