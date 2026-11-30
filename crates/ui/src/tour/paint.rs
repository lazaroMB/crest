//! The welcome tour drawn over the window.

use gpui::{
    AnyElement, Bounds, Context, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement as _, PathBuilder, Pixels, Size, Styled as _, Window, canvas,
    div, point, px,
};
use gpui_component::h_flex;

use super::anchors::Frames;
use super::state::{Action, Box2, Side, Step, place, shade};
use crate::kit::card::{
    Ink, card_body, card_button, card_close, card_column, card_footer, card_mark, card_pill,
    card_title, glow_card,
};

/// Something that can answer a button on the tour card.
pub trait Host: Sized + 'static {
    /// `action` was chosen.
    fn tour_act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>);
}

const CARD_W: f32 = 400.0;
const CARD_H: f32 = 300.0;
const CENTER_W: f32 = 440.0;
const CENTER_H: f32 = 360.0;

/// The tour for `step`, using the regions in `frames`.
pub fn layer<T: Host>(
    step: Step,
    frames: &Frames,
    viewport: Size<Pixels>,
    cx: &mut Context<T>,
) -> AnyElement {
    let window = Box2 {
        x: 0.0,
        y: 0.0,
        w: f32::from(viewport.width),
        h: f32::from(viewport.height),
    };
    let hole = step
        .anchor()
        .and_then(|anchor| frames.get(anchor).map(box2));
    let (card_w, card_h) = if step.anchor().is_none() {
        (CENTER_W, CENTER_H)
    } else {
        (CARD_W, CARD_H)
    };
    let card = place(window, hole, step.side(), card_w, card_h);
    let ink = Ink::of(cx);
    let dim = ink.dim;
    let copy = step.copy();
    let mut root = div()
        .id("tour")
        .debug_selector(|| "tour".to_owned())
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .size_full();
    if let Some(hole) = hole {
        for band in shade(window, hole) {
            root = root.child(dim_band(band, dim));
        }
        root = root.child(ring(hole, ink.accent)).child(catcher(hole, cx));
    } else {
        root = root.child(dim_band(window, dim));
    }
    let mut root = root.child(card_view(step, card, copy.title, copy.body, &ink, cx));
    if step.side() == Side::Above {
        root = root.child(
            div()
                .absolute()
                .left(px(card.x + card.w / 2.0 - 8.0))
                .top(px(card.y + card.h - 2.0))
                .text_color(ink.accent)
                .child("▼"),
        );
    }
    root.into_any_element()
}

fn box2(bounds: Bounds<Pixels>) -> Box2 {
    Box2 {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        w: f32::from(bounds.size.width),
        h: f32::from(bounds.size.height),
    }
}

fn at(box2: Box2) -> gpui::Div {
    div()
        .absolute()
        .left(px(box2.x))
        .top(px(box2.y))
        .w(px(box2.w))
        .h(px(box2.h))
}

fn dim_band(band: Box2, color: gpui::Hsla) -> AnyElement {
    at(band)
        .bg(color)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .into_any_element()
}

fn ring(hole: Box2, accent: Hsla) -> AnyElement {
    // The glow is a stroke around the rim. A shadow on the whole rectangle
    // fills the panel; the center has to stay clear.
    const PAD: f32 = 24.0;
    let frame = Box2 {
        x: hole.x - PAD,
        y: hole.y - PAD,
        w: hole.w + PAD * 2.0,
        h: hole.h + PAD * 2.0,
    };
    at(frame)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| glow_rim(bounds, PAD, accent, window),
            )
            .size_full(),
        )
        .into_any_element()
}

fn glow_rim(bounds: Bounds<Pixels>, inset: f32, accent: Hsla, window: &mut gpui::Window) {
    let layers = [(22.0, 0.08), (12.0, 0.16), (6.0, 0.38), (1.6, 0.92)];
    for (width, alpha) in layers {
        let mut path = PathBuilder::stroke(px(width));
        round_rect(&mut path, bounds, inset, 12.0);
        if let Ok(path) = path.build() {
            window.paint_path(path, accent.opacity(alpha));
        }
    }
}

fn round_rect(path: &mut PathBuilder, bounds: Bounds<Pixels>, inset: f32, radius: f32) {
    let x = f32::from(bounds.origin.x) + inset;
    let y = f32::from(bounds.origin.y) + inset;
    let w = (f32::from(bounds.size.width) - inset * 2.0).max(0.0);
    let h = (f32::from(bounds.size.height) - inset * 2.0).max(0.0);
    if w < 2.0 || h < 2.0 {
        return;
    }
    let r = radius.min(w / 2.0).min(h / 2.0);
    let p = |x: f32, y: f32| point(px(x), px(y));
    path.move_to(p(x + r, y));
    path.line_to(p(x + w - r, y));
    path.arc_to(p(r, r), px(0.), false, true, p(x + w, y + r));
    path.line_to(p(x + w, y + h - r));
    path.arc_to(p(r, r), px(0.), false, true, p(x + w - r, y + h));
    path.line_to(p(x + r, y + h));
    path.arc_to(p(r, r), px(0.), false, true, p(x, y + h - r));
    path.line_to(p(x, y + r));
    path.arc_to(p(r, r), px(0.), false, true, p(x + r, y));
    path.close();
}

fn catcher<T: Host>(hole: Box2, cx: &mut Context<T>) -> AnyElement {
    at(hole)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_: &mut T, _: &MouseDownEvent, _, cx| cx.stop_propagation()),
        )
        .into_any_element()
}

fn card_view<T: Host>(
    step: Step,
    card: Box2,
    title: &str,
    body: &str,
    ink: &Ink,
    cx: &mut Context<T>,
) -> AnyElement {
    let mut column = card_column();
    if let Some((n, total)) = step.progress() {
        column = column.child(card_pill(format!("Step {n} of {total}"), true, ink));
    }
    if matches!(step, Step::Welcome | Step::Done) {
        let done = step == Step::Done;
        column = column.child(card_mark(if done { "✓" } else { ">_" }, !done, ink));
    }
    column = column
        .child(card_title(title.to_owned(), ink))
        .child(card_body(body.to_owned(), ink))
        .child(buttons(step, ink, cx));
    if let Some(footer) = step.footer() {
        column = column.child(card_footer(footer, ink));
    }
    glow_card(at(card), ink, column)
        .id("tour-card")
        .child(close_button(ink, cx))
        .into_any_element()
}

fn close_button<T: Host>(ink: &Ink, cx: &mut Context<T>) -> AnyElement {
    card_close("tour-close", ink)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this: &mut T, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.tour_act(Action::Exit, window, cx);
            }),
        )
        .into_any_element()
}

fn buttons<T: Host>(step: Step, ink: &Ink, cx: &mut Context<T>) -> AnyElement {
    let specs: &[(&str, &str, bool, Action)] = match step {
        Step::Welcome => &[
            ("tour-exit", "Exit", false, Action::Exit),
            ("tour-next", "Next →", true, Action::Next),
        ],
        Step::NewChat | Step::Chats | Step::Timeline | Step::Prompt => &[
            ("tour-exit", "Exit", false, Action::Exit),
            ("tour-back", "Back", false, Action::Back),
            ("tour-next", "Next →", true, Action::Next),
        ],
        Step::Commands => &[
            ("tour-exit", "Exit", false, Action::Exit),
            ("tour-back", "Back", false, Action::Back),
            ("tour-next", "Finish ✓", true, Action::Next),
        ],
        Step::Done => &[
            ("tour-again", "See again", false, Action::Again),
            ("tour-begin", "Get started →", true, Action::Begin),
        ],
    };
    let mut row = h_flex().w_full().flex_wrap().gap_2().justify_center();
    for (id, label, primary, action) in specs {
        row = row.child(action_button(id, label, *primary, ink, *action, cx));
    }
    row.into_any_element()
}

fn action_button<T: Host>(
    id: &'static str,
    label: &'static str,
    primary: bool,
    ink: &Ink,
    action: Action,
    cx: &mut Context<T>,
) -> AnyElement {
    card_button(id, label, primary, ink)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this: &mut T, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.tour_act(action, window, cx);
            }),
        )
        .into_any_element()
}
