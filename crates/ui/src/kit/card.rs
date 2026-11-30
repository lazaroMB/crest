//! The glowing card of crest's guided moments: the welcome tour and the
//! key dialog. A rounded panel with an accent rim, a glow and waves in its
//! top-left corner, a mark, centered text and a row of buttons.
//!
//! The parts carry no click handler: the view that owns the card adds its
//! own (`on_mouse_down`, with its listener).

use gpui::{
    AnyElement, App, Bounds, BoxShadow, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, PathBuilder, Pixels, Point, SharedString, Stateful,
    Styled as _, canvas, div, hsla, point, px,
};
use gpui_component::{h_flex, v_flex};

use crate::theme::token;

/// Radius of the card's corners, in pixels.
const CARD_RADIUS: f32 = 18.0;

/// Colors of one card, taken from the theme.
#[derive(Debug, Clone, Copy)]
pub struct Ink {
    /// The rim, the glow and the primary button.
    pub accent: Hsla,
    /// Text on the accent.
    pub accent_fg: Hsla,
    /// The card's background.
    pub popover: Hsla,
    /// Titles and button labels.
    pub foreground: Hsla,
    /// Body text, footers and the close cross.
    pub muted: Hsla,
    /// The secondary button.
    pub button: Hsla,
    /// The secondary button's border.
    pub border: Hsla,
    /// The second dot of the mark.
    pub warning: Hsla,
    /// The third dot of the mark.
    pub success: Hsla,
    /// What covers the window behind the card.
    pub dim: Hsla,
}

impl Ink {
    /// The colors of the theme in use.
    #[must_use]
    pub fn of(cx: &App) -> Self {
        Self {
            accent: token(cx, "accent.bg"),
            accent_fg: token(cx, "accent.fg"),
            popover: token(cx, "popover.bg"),
            foreground: token(cx, "foreground"),
            muted: token(cx, "muted.fg"),
            button: token(cx, "button.bg"),
            border: token(cx, "border"),
            warning: token(cx, "warning.fg"),
            success: token(cx, "success.fg"),
            dim: token(cx, "background").opacity(0.72),
        }
    }
}

/// `base` (placed and sized by the caller) as the card around `content`:
/// the glow outside, then the rim, the background and the waves. A click on
/// it does not reach what is behind.
pub fn glow_card(base: gpui::Div, ink: &Ink, content: impl IntoElement) -> gpui::Div {
    base.rounded(px(CARD_RADIUS))
        .shadow(card_glow(ink.accent))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .size_full()
                .rounded(px(CARD_RADIUS))
                .overflow_hidden()
                .border_1()
                .border_color(ink.accent.opacity(0.85))
                .bg(ink.popover)
                .child(sweep(ink.accent))
                .child(content),
        )
}

/// The card's centered column, to fill with the parts below.
#[must_use]
pub fn card_column() -> gpui::Div {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_3()
        .px_5()
        .py_4()
        .text_center()
}

/// The card's title.
pub fn card_title(text: impl Into<SharedString>, ink: &Ink) -> gpui::Div {
    div()
        .w_full()
        .text_xl()
        .text_center()
        .font_weight(FontWeight::BOLD)
        .text_color(ink.foreground)
        .child(text.into())
}

/// The text under the title.
pub fn card_body(text: impl Into<SharedString>, ink: &Ink) -> gpui::Div {
    div()
        .w_full()
        .text_sm()
        .text_center()
        .text_color(ink.muted)
        .child(text.into())
}

/// The small line at the bottom of the card.
pub fn card_footer(text: impl Into<SharedString>, ink: &Ink) -> gpui::Div {
    div()
        .w_full()
        .text_xs()
        .text_center()
        .text_color(ink.muted)
        .child(text.into())
}

fn card_glow(accent: Hsla) -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(0.), accent.opacity(0.45))
            .blur_radius(px(18.))
            .spread_radius(px(1.)),
        // design: fixed color (a drop shadow is dark in every theme)
        BoxShadow::new(px(0.), px(18.), hsla(0.0, 0.0, 0.0, 0.45)).blur_radius(px(28.)),
    ]
}

fn sweep(accent: Hsla) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint_waves(bounds, accent, window),
    )
    .absolute()
    .top(px(0.))
    .left(px(0.))
    .size_full()
    .into_any_element()
}

/// Three nested waves in the top-left, each with its own edge, so the
/// corner reads as stacked curves instead of one blob.
fn paint_waves(bounds: Bounds<Pixels>, accent: Hsla, window: &mut gpui::Window) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    let waves = [
        (0.22, 0.42, 0.20, 0.32, 0.02, 0.08, 0.22),
        (0.48, 0.28, 0.12, 0.20, 0.0, 0.05, 0.13),
        (0.72, 0.15, 0.06, 0.11, 0.0, 0.03, 0.07),
    ];
    for (alpha, top, drop, cx, cy, dx, dy) in waves {
        fill_wave(
            window,
            bounds.origin,
            accent.opacity(alpha),
            w * top,
            h * drop,
            (w * cx, h * cy),
            (w * dx, h * dy),
        );
        stroke_wave(
            window,
            bounds.origin,
            accent.opacity((alpha + 0.28).min(0.9)),
            w * top,
            h * drop,
            (w * cx, h * cy),
            (w * dx, h * dy),
        );
    }
}

fn fill_wave(
    window: &mut gpui::Window,
    origin: Point<Pixels>,
    color: Hsla,
    top: f32,
    drop: f32,
    ctrl_a: (f32, f32),
    ctrl_b: (f32, f32),
) {
    let p = |x: f32, y: f32| origin + point(px(x), px(y));
    let mut path = PathBuilder::fill();
    path.move_to(p(0.0, 0.0));
    path.line_to(p(top, 0.0));
    path.cubic_bezier_to(p(0.0, drop), p(ctrl_a.0, ctrl_a.1), p(ctrl_b.0, ctrl_b.1));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn stroke_wave(
    window: &mut gpui::Window,
    origin: Point<Pixels>,
    color: Hsla,
    top: f32,
    drop: f32,
    ctrl_a: (f32, f32),
    ctrl_b: (f32, f32),
) {
    let p = |x: f32, y: f32| origin + point(px(x), px(y));
    let mut path = PathBuilder::stroke(px(1.5));
    path.move_to(p(top, 0.0));
    path.cubic_bezier_to(p(0.0, drop), p(ctrl_a.0, ctrl_a.1), p(ctrl_b.0, ctrl_b.1));
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// A small pill in the accent: the tour's step count, or the chosen one of
/// a few choices (`on`); a choice that is not chosen is muted.
pub fn card_pill(text: impl Into<SharedString>, on: bool, ink: &Ink) -> gpui::Div {
    let pill = div()
        .px_2()
        .py(px(2.))
        .rounded_full()
        .border_1()
        .text_xs()
        .child(text.into());
    if on {
        pill.border_color(ink.accent.opacity(0.7))
            .bg(ink.accent.opacity(0.16))
            .text_color(ink.accent)
    } else {
        pill.border_color(ink.border.opacity(0.7))
            .text_color(ink.muted)
    }
}

/// The glowing tile at the top of a card: `symbol` under three dots (no
/// dots when `dots` is false).
pub fn card_mark(symbol: &'static str, dots: bool, ink: &Ink) -> AnyElement {
    let mut face = v_flex()
        .items_center()
        .justify_center()
        .gap_1()
        .w(px(78.))
        .h(px(58.))
        .rounded(px(12.))
        .border_1()
        .border_color(ink.accent)
        .bg(ink.popover)
        .shadow(vec![
            BoxShadow::new(px(0.), px(0.), ink.accent.opacity(0.7)).blur_radius(px(16.)),
        ]);
    if dots {
        face = face.child(
            h_flex()
                .gap_1()
                .child(dot(ink.accent))
                .child(dot(ink.warning))
                .child(dot(ink.success)),
        );
    }
    div()
        .flex()
        .justify_center()
        .child(
            face.child(
                div()
                    .text_color(ink.foreground)
                    .font_weight(FontWeight::BOLD)
                    .child(symbol),
            ),
        )
        .into_any_element()
}

fn dot(color: Hsla) -> AnyElement {
    div()
        .size(px(6.))
        .rounded_full()
        .bg(color)
        .into_any_element()
}

/// The `×` in the card's top-right corner; `id` is also its debug selector.
pub fn card_close(id: &'static str, ink: &Ink) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .absolute()
        .top(px(10.))
        .right(px(12.))
        .px_1()
        .text_sm()
        .text_color(ink.muted)
        .cursor_pointer()
        .child("×")
}

/// A button of the card's row: `primary` is the accent one that glows, the
/// others are quiet; `id` is also its debug selector.
pub fn card_button(
    id: &'static str,
    label: &'static str,
    primary: bool,
    ink: &Ink,
) -> Stateful<gpui::Div> {
    let button = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .px_4()
        .py(px(7.))
        .min_w(px(104.))
        .flex()
        .flex_shrink_0()
        .justify_center()
        .rounded(px(10.))
        .text_sm()
        .cursor_pointer()
        .child(label);
    if primary {
        button.bg(ink.accent).text_color(ink.accent_fg).shadow(vec![
            BoxShadow::new(px(0.), px(0.), ink.accent.opacity(0.5)).blur_radius(px(12.)),
        ])
    } else {
        button
            .bg(ink.button)
            .text_color(ink.foreground)
            .border_1()
            .border_color(ink.border.opacity(0.7))
    }
}
