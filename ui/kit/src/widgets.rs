//! The design system's controls, for every screen to share: buttons, the text field,
//! list rows, status marks, the banner, and the ring around whatever has the keyboard.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use iced::advanced::svg::Renderer as _;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{self, Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::widget::text::Wrapping;
use iced::border::Radius;
use iced::widget::{button, center, column, container, mouse_area, opaque, row, scrollable, space, stack, svg, text_input};
use iced::{Alignment, Border, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, window};

use crate::icons::{Icon, icon};
use crate::style::tokens::{radius, shadow, size, space as sp, text_style as ts};
use crate::style::{PALETTE, filled, floating, kbd, pad, styled};

/// Between a status mark and its words, and between a field and its label and help.
pub const TIGHT: f32 = 6.0;
pub const SMALL_ICON: f32 = 16.0;
const BUTTON_ICON: f32 = 18.0;
const CLOSE_SIZE: f32 = 28.0;
/// The Show button inside a field, and the room the text leaves for it.
const SHOW_HEIGHT: f32 = 30.0;
const SHOW_GAP: f32 = 2.0;
const SHOW_ROOM: f32 = 76.0;
/// The design has no scrollbar. This one fits in the padding at the end of a row, beside
/// the focus ring.
const BAR: f32 = 4.0;
const BAR_MARGIN: f32 = 6.0;
/// The Switch: its track, its thumb, and how far the thumb is from the track's edge (3 inside
/// a border of 1).
const SWITCH_WIDTH: f32 = 40.0;
const SWITCH_HEIGHT: f32 = 24.0;
const SWITCH_THUMB: f32 = 16.0;
const SWITCH_INSET: f32 = 4.0;
/// The slider: its track, its thumb, and the room for the value beside it.
const SLIDER_TRACK: f32 = 200.0;
const SLIDER_RAIL: f32 = 4.0;
const SLIDER_THUMB: f32 = 16.0;
const SLIDER_VALUE: f32 = 36.0;
/// The connecting ring goes round in this many steps, one second in all. Drawing it as often
/// as the screen could show it would keep the GPU busy for a small ring.
const STEPS: u32 = 30;
const STEP: Duration = Duration::from_nanos(1_000_000_000 / STEPS as u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Quiet,
    /// What asks for something that can't be undone, such as a powerwash: outlined, in `danger`.
    Danger,
}

/// A button (Button). `focused` draws the ring.
pub fn push<'a, M: Clone + 'a>(label: &'a str, kind: Kind, focused: bool, message: M) -> Element<'a, M> {
    push_sized(None, label, kind, size::CONTROL_HEIGHT, focused, Some(message))
}

/// The same with an icon before the label. Without a message it's disabled, and something
/// near it has to say why.
pub fn push_icon<'a, M: Clone + 'a>(glyph: Icon, label: &'a str, kind: Kind, focused: bool, message: Option<M>) -> Element<'a, M> {
    push_sized(Some(glyph), label, kind, size::CONTROL_HEIGHT, focused, message)
}

fn push_sized<'a, M: Clone + 'a>(
    glyph: Option<Icon>,
    label: &'a str,
    kind: Kind,
    height: f32,
    focused: bool,
    message: Option<M>,
) -> Element<'a, M> {
    let p = PALETTE;
    let (ink, fill, hover, line) = match kind {
        // Outlined, it is plain when it can't be pressed: a danger button that waits for a word.
        Kind::Secondary | Kind::Danger if message.is_none() => (p.ink_disabled, None, p.surface, Some(p.line)),
        Kind::Primary => (p.on_accent, Some(p.accent), p.accent_hover, None),
        Kind::Secondary => (p.ink, None, p.surface_hover, Some(p.line_strong)),
        Kind::Quiet => (p.accent, None, p.surface_hover, None),
        Kind::Danger => (p.danger, None, p.surface_hover, Some(p.danger)),
    };
    let side = if kind == Kind::Quiet { sp::S3 } else { sp::S4 };
    let label = styled(label, ts::LABEL).wrapping(Wrapping::None).height(Length::Fill).align_y(Alignment::Center);
    let label = match glyph {
        Some(glyph) => row![icon(glyph, BUTTON_ICON, ink), label].spacing(sp::S2).align_y(Alignment::Center).into(),
        None => Element::from(label),
    };
    let control = button(label)
        .height(height)
        .padding([0.0, pad(side)])
        .style(move |_, status| {
            let background = match status {
                button::Status::Hovered | button::Status::Pressed => Some(hover),
                button::Status::Active | button::Status::Disabled => fill,
            };
            let border = match line {
                Some(color) => Border { color, width: size::BORDER_WIDTH, radius: radius::MD.into() },
                None => Border { radius: radius::MD.into(), ..Border::default() },
            };
            button::Style { background: background.map(Into::into), text_color: ink, border, ..button::Style::default() }
        })
        .on_press_maybe(message);
    focus_ring(control, radius::MD, focused)
}

/// A text field with its label, and help or an error under it (TextField).
pub struct Field<'a, M> {
    pub id: &'static str,
    pub label: std::borrow::Cow<'a, str>,
    pub value: &'a str,
    pub help: Option<&'a str>,
    pub error: Option<&'a str>,
    pub focused: bool,
    /// It can't be changed right now.
    pub locked: bool,
    /// Makes it a password field.
    pub secret: Option<Secret<M>>,
}

/// What a password field has besides.
pub struct Secret<M> {
    /// The password can be read.
    pub shown: bool,
    /// The Show button has the keyboard.
    pub focused: bool,
    pub toggle: M,
    pub caps_lock: bool,
}

pub fn field<'a, M: Clone + 'a>(f: Field<'a, M>, on_input: impl Fn(String) -> M + 'a, on_submit: M) -> Element<'a, M> {
    let p = PALETTE;
    let room = if f.secret.is_some() { SHOW_ROOM } else { pad(sp::S4) };
    let input = entry(f.id, "", f.value, f.error.is_some())
        .on_input_maybe((!f.locked).then_some(on_input))
        .on_submit(on_submit)
        .secure(f.secret.as_ref().is_some_and(|s| !s.shown))
        .padding(iced::Padding { right: room, ..ENTRY_PADDING });
    let input = focus_ring(input, radius::MD, f.focused);
    let mut field = column![styled(f.label, ts::LABEL)].spacing(TIGHT);
    let mut caps_lock = false;
    field = field.push(match f.secret {
        None => input,
        Some(secret) => {
            caps_lock = secret.caps_lock && f.focused;
            let label = if secret.shown { "Hide" } else { "Show" };
            let show = push_sized(None, label, Kind::Quiet, SHOW_HEIGHT, secret.focused, Some(secret.toggle));
            let at_the_end = container(show).align_right(Length::Fill).center_y(size::CONTROL_HEIGHT).padding(iced::Padding { right: SHOW_GAP, ..iced::Padding::ZERO });
            stack![input, at_the_end].into()
        }
    });
    if let Some(error) = f.error {
        field = field.push(alert(error, ts::CAPTION));
    } else if let Some(help) = f.help {
        field = field.push(styled(help, ts::CAPTION).color(p.ink_muted));
    }
    if caps_lock {
        let words = styled("Caps Lock is on", ts::CAPTION).color(p.ink_muted);
        field = field.push(row![icon(Icon::ArrowUp, SMALL_ICON, p.ink_muted), words].spacing(sp::S1).align_y(Alignment::Center));
    }
    field.into()
}

const ENTRY_PADDING: iced::Padding = {
    let above = (size::CONTROL_HEIGHT - ts::BODY.line_height) / 2.0;
    iced::Padding { top: above, right: pad(sp::S4), bottom: above, left: pad(sp::S4) }
};

/// What is typed into, without the words around it. `hint` shows while it is empty.
pub fn entry<'a, M: Clone + 'a>(id: &'static str, hint: &str, value: &str, wrong: bool) -> text_input::TextInput<'a, M> {
    let p = PALETTE;
    let line = match wrong {
        true => Border { color: p.status_error, width: 2.0, radius: radius::MD.into() },
        false => Border { color: p.line_strong, width: size::BORDER_WIDTH, radius: radius::MD.into() },
    };
    text_input(hint, value)
        .id(id)
        .size(ts::BODY.size)
        .line_height(iced::widget::text::LineHeight::Absolute(ts::BODY.line_height.into()))
        .padding(ENTRY_PADDING)
        .style(move |_, _| text_input::Style {
            background: p.surface_raised.into(),
            border: line,
            icon: p.ink_muted,
            placeholder: p.ink_muted,
            value: p.ink,
            selection: p.surface_selected,
        })
}

/// A group of rows with hairlines between them (ListRow).
pub fn list<'a, M: 'a>(rows: impl IntoIterator<Item = Element<'a, M>>) -> Element<'a, M> {
    let mut list = column![];
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            list = list.push(hairline());
        }
        list = list.push(row);
    }
    list.width(Length::Fill).into()
}

/// Rows that may be more than fit. The bar shows only when they are.
pub fn scrolling<'a, M: 'a>(id: &'static str, rows: impl Into<Element<'a, M>>) -> scrollable::Scrollable<'a, M> {
    let bar = scrollable::Scrollbar::new().width(BAR).scroller_width(BAR).margin(BAR_MARGIN);
    scrollable(rows).id(id).direction(scrollable::Direction::Vertical(bar)).style(|theme, status| {
        let mut style = scrollable::default(theme, status);
        style.vertical_rail.background = None;
        style.vertical_rail.scroller = scrollable::Scroller {
            background: PALETTE.line_strong.into(),
            border: Border { radius: (BAR / 2.0).into(), ..Border::default() },
        };
        style
    })
}

/// The corners of row `at` of `rows`: those of the group, at its ends.
pub fn row_corners(at: usize, rows: usize) -> Radius {
    let round = |yes| if yes { radius::LG } else { 0.0 };
    Radius::default().top(round(at == 0)).bottom(round(at + 1 == rows))
}

/// A row that can be pressed (ListRow). Without a message it's disabled.
pub fn list_row<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    height: f32,
    corners: Radius,
    focused: bool,
    message: Option<M>,
) -> Element<'a, M> {
    row_button(content, height, sp::S4, corners, false, focused, message)
}

/// The same with any padding at the sides, and filled while it's the one selected.
pub fn row_button<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    height: f32,
    sides: f32,
    corners: Radius,
    selected: bool,
    focused: bool,
    message: Option<M>,
) -> Element<'a, M> {
    let control = button(container(content).width(Length::Fill).center_y(Length::Fill))
        .width(Length::Fill)
        .height(height)
        .padding([0.0, sides])
        .style(move |_, status| row_style(status, selected, corners))
        .on_press_maybe(message);
    ring(control, corners, true, focused.then_some(PALETTE.focus_ring))
}

fn row_style(status: button::Status, selected: bool, corners: Radius) -> button::Style {
    let p = PALETTE;
    let background = match status {
        _ if selected => Some(p.surface_selected),
        button::Status::Hovered | button::Status::Pressed => Some(p.surface_hover),
        button::Status::Active | button::Status::Disabled => None,
    };
    button::Style {
        background: background.map(Into::into),
        text_color: p.ink,
        border: Border { radius: corners, ..Border::default() },
        ..button::Style::default()
    }
}

/// A row of a settings page (ListRow): at least `least` high, and taller when its words wrap.
/// A tall row has room above and below them.
pub fn setting_row<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, least: f32, corners: Radius, focused: bool, message: Option<M>) -> Element<'a, M> {
    let above = if least > size::ROW_HEIGHT { sp::S3 } else { 0.0 };
    let inside = row![container(content).width(Length::Fill), space().height(least - 2.0 * above)].align_y(Alignment::Center);
    let control = button(inside)
        .width(Length::Fill)
        .padding([above, sp::S4])
        .style(move |_, status| row_style(status, false, corners))
        .on_press_maybe(message);
    ring(control, corners, true, focused.then_some(PALETTE.focus_ring))
}

/// An on/off setting (Switch): the word, then the track with its thumb. It takes no presses
/// itself: the row it is in does.
pub fn switch<'a, M: 'a>(on: bool) -> Element<'a, M> {
    let p = PALETTE;
    let thumb = container(space().width(SWITCH_THUMB).height(SWITCH_THUMB)).style(filled(if on { p.on_accent } else { p.ink_muted }, None, radius::FULL));
    let track = container(thumb)
        .width(SWITCH_WIDTH)
        .center_y(SWITCH_HEIGHT)
        .padding([0.0, SWITCH_INSET])
        .align_x(if on { Alignment::End } else { Alignment::Start })
        .style(if on { filled(p.accent, Some(p.accent), radius::FULL) } else { filled(Color::TRANSPARENT, Some(p.line_strong), radius::FULL) });
    let word = styled(if on { "On" } else { "Off" }, ts::CAPTION).color(p.ink_muted);
    row![word, track].spacing(sp::S2).align_y(Alignment::Center).into()
}

/// A level from 0 to 100 in steps of 10 (the design's slider): the value in words, then the
/// track. `off` writes "Off" and greys the fill, as for a volume that is off. The keys are the
/// program's to handle; the mouse can take hold of it.
pub fn slider<'a, M: Clone + 'a>(percent: u8, off: bool, on_change: impl Fn(u8) -> M + 'a) -> Element<'a, M> {
    let p = PALETTE;
    assert!(percent <= 100, "a slider goes up to 100, not {percent}");
    let words = if off || percent == 0 { "Off".to_owned() } else { format!("{percent}%") };
    let value = container(styled(words, ts::CAPTION).color(p.ink_muted)).width(SLIDER_VALUE).align_right(SLIDER_VALUE);
    let reach = SLIDER_TRACK * f32::from(percent) / 100.0;
    let part = |width: f32, color: Color| container(space().width(width).height(SLIDER_RAIL)).style(filled(color, None, radius::FULL));
    // The thumb overhangs the ends of the track by half its width, so the drawing is that much wider.
    let rail = container(row![part(reach, if off { p.ink_muted } else { p.accent }), part(SLIDER_TRACK - reach, p.line_strong)])
        .padding([0.0, SLIDER_THUMB / 2.0])
        .center_y(SLIDER_THUMB);
    let thumb = container(space().width(SLIDER_THUMB).height(SLIDER_THUMB)).style(filled(if off { p.ink_muted } else { p.accent }, None, radius::FULL));
    let thumb = container(thumb).padding(iced::Padding { left: reach, ..iced::Padding::ZERO });
    // iced's slider puts the middle of its handle where this one's is, and draws nothing here.
    let hold = iced::widget::slider(0..=100u8, percent, on_change)
        .step(10u8)
        .width(SLIDER_TRACK + SLIDER_THUMB)
        .height(SLIDER_THUMB)
        .style(|_, _| iced::widget::slider::Style {
            rail: iced::widget::slider::Rail {
                backgrounds: (Color::TRANSPARENT.into(), Color::TRANSPARENT.into()),
                width: 0.0,
                border: Border::default(),
            },
            handle: iced::widget::slider::Handle {
                shape: iced::widget::slider::HandleShape::Circle { radius: SLIDER_THUMB / 2.0 },
                background: Color::TRANSPARENT.into(),
                border_width: 0.0,
                border_color: Color::TRANSPARENT,
            },
        });
    row![value, stack![rail, thumb, hold]].spacing(sp::S3).align_y(Alignment::Center).into()
}

/// The marks of StatusIndicator. They always come with a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Online,
    Offline,
    /// A ring open a quarter, which turns: something is being waited for.
    Connecting,
}

pub fn mark<'a, M: 'a>(which: Mark) -> Element<'a, M> {
    const ONLINE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="5"/></svg>"#;
    const OFFLINE: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="4" fill="none" stroke="black" stroke-width="2"/></svg>"#;
    let (bytes, color) = match which {
        Mark::Online => (ONLINE, PALETTE.status_online),
        Mark::Offline => (OFFLINE, PALETTE.status_offline),
        Mark::Connecting => return Element::new(Turning),
    };
    svg(svg::Handle::from_memory(bytes))
        .width(size::STATUS_DOT)
        .height(size::STATUS_DOT)
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}

/// The connecting ring. All of them turn together. Each step is a drawing of its own: iced's
/// software renderer turns a drawing around the wrong point.
struct Turning;

impl Turning {
    fn now() -> svg::Handle {
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        static RINGS: LazyLock<Vec<svg::Handle>> = LazyLock::new(|| (0..STEPS).map(Turning::at).collect());
        let step = START.elapsed().as_nanos() / STEP.as_nanos() % u128::from(STEPS);
        RINGS[step as usize].clone()
    }

    fn at(step: u32) -> svg::Handle {
        let angle = step as f32 * 360.0 / STEPS as f32;
        svg::Handle::from_memory(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path transform="rotate({angle} 5 5)" d="M7.83 7.83A4 4 0 1 1 7.83 2.17" fill="none" stroke="black" stroke-width="2"/></svg>"#
        ).into_bytes())
    }
}

impl<M> Widget<M, Theme, Renderer> for Turning {
    fn size(&self) -> Size<Length> {
        Size::new(size::STATUS_DOT.into(), size::STATUS_DOT.into())
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, _: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::new(size::STATUS_DOT, size::STATUS_DOT))
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && layout.bounds().intersects(viewport)
        {
            shell.request_redraw_at(*now + STEP);
        }
    }

    fn draw(&self, _: &Tree, renderer: &mut Renderer, _: &Theme, _: &renderer::Style, layout: Layout<'_>, _: mouse::Cursor, viewport: &Rectangle) {
        let ring = advanced::svg::Svg::new(Turning::now()).color(PALETTE.status_connecting);
        renderer.draw_svg(ring, layout.bounds(), *viewport);
    }
}

/// Something under way: the connecting ring and what it is.
pub fn working<'a, M: 'a>(words: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, M> {
    row![mark(Mark::Connecting), styled(words, ts::BODY)].spacing(TIGHT).align_y(Alignment::Center).into()
}

/// A sentence in the error colour, with the alert icon on its first line.
pub fn alert<'a, M: 'a>(sentence: impl iced::widget::text::IntoFragment<'a>, style: crate::style::tokens::TextStyle) -> Element<'a, M> {
    let color = PALETTE.status_error;
    let mark = container(icon(Icon::Alert, SMALL_ICON, color)).center_y(style.line_height);
    row![mark, styled(sentence, style).color(color)].spacing(TIGHT).into()
}

/// An error that lasts (StatusBanner): a strong sentence, then what Sunday does about it.
pub fn banner<'a, M: 'a>(glyph: Icon, strong: String, muted: String, action: Option<Element<'a, M>>) -> Element<'a, M> {
    let p = PALETTE;
    let mark = container(icon(glyph, size::ICON_SIZE, p.danger)).center_y(ts::BODY.line_height);
    let words = column![styled(strong, ts::BODY_STRONG), styled(muted, ts::BODY).color(p.ink_muted)].width(Length::Fill);
    let text = row![mark, words].spacing(sp::S3).width(Length::Fill);
    let mut banner = row![text].spacing(sp::S3).align_y(Alignment::Center);
    if let Some(action) = action {
        banner = banner.push(action);
    }
    container(banner)
        .padding([sp::S3, sp::S4])
        .width(Length::Fill)
        .style(filled(p.danger_soft, None, radius::LG))
        .into()
}

/// A notice over a screen (BatteryNotice): a strong sentence, then more about it. With a message
/// to close it, it has a button for the mouse; it takes no key.
pub fn notice<'a, M: Clone + 'a>(mark: impl Into<Element<'a, M>>, strong: String, more: impl Into<Element<'a, M>>, close: Option<M>) -> Element<'a, M> {
    let p = PALETTE;
    let words = column![styled(strong, ts::BODY_STRONG), more.into()];
    let close = close.map(|close| {
        button(container(icon(Icon::Close, SMALL_ICON, p.ink_muted)).center(CLOSE_SIZE))
            .padding(0)
            .style(move |_, status| button::Style {
                background: matches!(status, button::Status::Hovered | button::Status::Pressed).then(|| p.surface_hover.into()),
                border: Border { radius: radius::MD.into(), ..Border::default() },
                ..button::Style::default()
            })
            .on_press(close)
    });
    let mark = container(mark).center_y(ts::BODY.line_height);
    container(row![mark, words].push(close).spacing(sp::S3))
        .padding([pad(sp::S3), pad(sp::S4)])
        .max_width(size::TOAST_MAX)
        .style(floating(p.surface_raised, Some(p.line_strong), radius::LG, shadow::OVERLAY))
        .into()
}

/// Where notices are on a screen: in the middle of its top, or below its bar.
pub fn notices<'a, M: 'a>(below: f32, notices: Vec<Element<'a, M>>) -> Element<'a, M> {
    let notices = column(notices).spacing(sp::S2).align_x(Alignment::Center);
    container(notices).padding(iced::Padding { top: below + sp::S4, ..iced::Padding::ZERO }).center_x(Length::Fill).into()
}

/// Lays a panel over a screen, in the middle. What is under it can't be clicked; `away` is
/// what a click beside the panel means.
pub fn over<'a, M: Clone + 'a>(screen: Element<'a, M>, panel: Element<'a, M>, dim: bool, away: M) -> Element<'a, M> {
    let mut beside = center(opaque(panel));
    if dim {
        beside = beside.style(filled(PALETTE.scrim, None, 0.0));
    }
    stack![screen, opaque(mouse_area(beside).on_press(away))].into()
}

/// A question that has to be answered first (Dialog): what it is, what will happen, and the
/// buttons in reading order.
pub fn dialog<'a, M: 'a>(question: String, body: Vec<String>, actions: Vec<Element<'a, M>>) -> Element<'a, M> {
    dialog_of(question, body.into_iter().map(|sentence| styled(sentence, ts::BODY).into()).collect(), actions)
}

/// The same with paragraphs that are more than plain sentences (`sentence`).
pub fn dialog_of<'a, M: 'a>(question: String, body: Vec<Element<'a, M>>, actions: Vec<Element<'a, M>>) -> Element<'a, M> {
    let body = column(body).spacing(sp::S3);
    let actions = container(iced::widget::Row::from_vec(actions).spacing(sp::S3))
        .align_right(Length::Fill)
        .padding(iced::Padding { top: sp::S2, ..iced::Padding::ZERO });
    let content = column![styled(question, ts::TITLE), body, actions].spacing(sp::S4);
    container(content)
        .width(size::PANEL_WIDTH)
        .padding(sp::S6)
        .style(floating(PALETTE.surface_raised, None, radius::XL, shadow::OVERLAY))
        .into()
}

/// A sentence in body text, with words in it that are to be typed as they are: those are in the
/// mono face, as the design has them. Each part says whether it is such a word.
pub fn sentence<'a, M: 'a>(parts: Vec<(String, bool)>) -> Element<'a, M> {
    use iced::font::{Family, Weight};
    let typed = iced::Font { family: Family::Name(crate::style::MONO), weight: Weight::Medium, ..iced::Font::DEFAULT };
    let spans: Vec<iced::widget::text::Span<'a, (), iced::Font>> =
        parts.into_iter().map(|(words, is_typed)| iced::widget::span(words).font_maybe(is_typed.then_some(typed))).collect();
    iced::widget::rich_text(spans)
        .size(ts::BODY.size)
        .line_height(iced::widget::text::LineHeight::Absolute(ts::BODY.line_height.into()))
        .font(iced::Font { family: Family::Name(crate::style::SANS), weight: ts::BODY.weight, ..iced::Font::DEFAULT })
        .color(PALETTE.ink)
        .into()
}

/// A key and what it does, for the line of hints at the bottom of a screen.
pub fn hint<'a, M: 'a>(key: &'a str, does: &'a str) -> Element<'a, M> {
    row![kbd(key, false), styled(does, ts::CAPTION).color(PALETTE.ink_muted)]
        .spacing(sp::S2)
        .align_y(Alignment::Center)
        .into()
}

/// A hairline across a list, between two rows.
fn hairline<'a, M: 'a>() -> Element<'a, M> {
    container(space().width(Length::Fill).height(size::BORDER_WIDTH)).style(filled(PALETTE.line, None, 0.0)).into()
}

/// Draws the focus ring around a control, outside it and without moving anything: 2
/// wide, with a gap of 2 (the design's `:focus-visible` outline). iced has no outline.
pub fn focus_ring<'a, M: 'a>(control: impl Into<Element<'a, M>>, corner: f32, focused: bool) -> Element<'a, M> {
    ring(control, corner.into(), false, focused.then_some(PALETTE.focus_ring))
}

/// The same in any colour, or none, for programs that have a look of their own. `inside` is for
/// rows, which touch their neighbours: the ring and its gap are within them then.
pub fn ring<'a, M: 'a>(control: impl Into<Element<'a, M>>, corners: Radius, inside: bool, color: Option<Color>) -> Element<'a, M> {
    Element::new(FocusRing { control: control.into(), corners, inside, color })
}

struct FocusRing<'a, M> {
    control: Element<'a, M>,
    corners: Radius,
    inside: bool,
    /// None draws no ring.
    color: Option<Color>,
}

impl<M> Widget<M, Theme, Renderer> for FocusRing<'_, M> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.control)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.control));
    }

    fn size(&self) -> Size<Length> {
        self.control.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.control.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let node = self.control.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(node.size(), vec![node])
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.control.as_widget_mut().operate(&mut tree.children[0], inner(layout), renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let control = self.control.as_widget_mut();
        control.update(&mut tree.children[0], event, inner(layout), cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.control.as_widget().mouse_interaction(&tree.children[0], inner(layout), cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.control.as_widget().draw(&tree.children[0], renderer, theme, style, inner(layout), cursor, viewport);
        if let Some(color) = self.color {
            let (bounds, grow) = if self.inside {
                (layout.bounds().shrink(size::FOCUS_RING_OFFSET), -size::FOCUS_RING_OFFSET)
            } else {
                let out = size::FOCUS_RING_OFFSET + size::FOCUS_RING_WIDTH;
                (layout.bounds().expand(out), out)
            };
            let corner = |radius: f32| (radius + grow).max(0.0);
            let quad = renderer::Quad {
                bounds,
                border: Border {
                    color,
                    width: size::FOCUS_RING_WIDTH,
                    radius: Radius {
                        top_left: corner(self.corners.top_left),
                        top_right: corner(self.corners.top_right),
                        bottom_right: corner(self.corners.bottom_right),
                        bottom_left: corner(self.corners.bottom_left),
                    },
                },
                ..renderer::Quad::default()
            };
            renderer.fill_quad(quad, Color::TRANSPARENT);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.control.as_widget_mut().overlay(&mut tree.children[0], inner(layout), renderer, viewport, translation)
    }
}

fn inner(layout: Layout<'_>) -> Layout<'_> {
    layout.children().next().expect("layout() puts the control inside")
}
