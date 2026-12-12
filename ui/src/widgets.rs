//! The design system's controls, for every screen to share: buttons, the text field,
//! status marks, the banner, and the ring around whatever has the keyboard.

use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, row, space, svg, text_input};
use iced::{Alignment, Border, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

use crate::icons::{Icon, icon};
use crate::style::tokens::{radius, size, space as sp, text_style as ts};
use crate::style::{PALETTE, filled, kbd, pad, styled};

/// Between a status mark and its words, and between a field and its label and help.
pub const TIGHT: f32 = 6.0;
const SMALL_ICON: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Quiet,
}

/// A button (Button). `focused` draws the ring.
pub fn push<'a, M: Clone + 'a>(label: &'a str, kind: Kind, focused: bool, message: M) -> Element<'a, M> {
    let p = PALETTE;
    let (ink, fill, hover, line) = match kind {
        Kind::Primary => (p.on_accent, Some(p.accent), p.accent_hover, None),
        Kind::Secondary => (p.ink, None, p.surface_hover, Some(p.line_strong)),
        Kind::Quiet => (p.accent, None, p.surface_hover, None),
    };
    let side = if kind == Kind::Quiet { sp::S3 } else { sp::S4 };
    let control = button(styled(label, ts::LABEL).wrapping(Wrapping::None).height(Length::Fill).align_y(Alignment::Center))
        .height(size::CONTROL_HEIGHT)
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
        .on_press(message);
    focus_ring(control, radius::MD, focused)
}

/// A text field with its label, and help or an error under it (TextField).
pub struct Field<'a> {
    pub id: &'static str,
    pub label: &'a str,
    pub value: &'a str,
    pub help: &'a str,
    pub error: Option<&'a str>,
    pub focused: bool,
}

pub fn field<'a, M: Clone + 'a>(f: Field<'a>, on_input: impl Fn(String) -> M + 'a, on_submit: M) -> Element<'a, M> {
    let p = PALETTE;
    let line = match f.error {
        Some(_) => Border { color: p.status_error, width: 2.0, radius: radius::MD.into() },
        None => Border { color: p.line_strong, width: size::BORDER_WIDTH, radius: radius::MD.into() },
    };
    let input = text_input("", f.value)
        .id(f.id)
        .on_input(on_input)
        .on_submit(on_submit)
        .size(ts::BODY.size)
        .line_height(iced::widget::text::LineHeight::Absolute(ts::BODY.line_height.into()))
        .padding([(size::CONTROL_HEIGHT - ts::BODY.line_height) / 2.0, pad(sp::S4)])
        .style(move |_, _| text_input::Style {
            background: p.surface_raised.into(),
            border: line,
            icon: p.ink_muted,
            placeholder: p.ink_muted,
            value: p.ink,
            selection: p.surface_selected,
        });
    let under = match f.error {
        Some(error) => alert(error, ts::CAPTION),
        None => styled(f.help, ts::CAPTION).color(p.ink_muted).into(),
    };
    column![styled(f.label, ts::LABEL), focus_ring(input, radius::MD, f.focused), under].spacing(TIGHT).into()
}

/// The marks of StatusIndicator. They always come with a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Online,
    Offline,
    /// A ring open a quarter. It stands still, as the design has it with reduced motion.
    Connecting,
}

pub fn mark<'a>(which: Mark) -> svg::Svg<'a> {
    const ONLINE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="5"/></svg>"#;
    const OFFLINE: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="4" fill="none" stroke="black" stroke-width="2"/></svg>"#;
    const CONNECTING: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M7.83 7.83A4 4 0 1 1 7.83 2.17" fill="none" stroke="black" stroke-width="2"/></svg>"#;
    let (bytes, color) = match which {
        Mark::Online => (ONLINE, PALETTE.status_online),
        Mark::Offline => (OFFLINE, PALETTE.status_offline),
        Mark::Connecting => (CONNECTING, PALETTE.status_connecting),
    };
    svg(svg::Handle::from_memory(bytes))
        .width(size::STATUS_DOT)
        .height(size::STATUS_DOT)
        .style(move |_, _| svg::Style { color: Some(color) })
}

/// Something under way: the connecting ring and what it is.
pub fn working<'a, M: 'a>(words: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, M> {
    row![mark(Mark::Connecting), styled(words, ts::BODY)].spacing(TIGHT).align_y(Alignment::Center).into()
}

/// A sentence in the error colour, with the alert icon on its first line.
pub fn alert<'a, M: 'a>(sentence: &'a str, style: crate::style::tokens::TextStyle) -> Element<'a, M> {
    let color = PALETTE.status_error;
    let mark = container(icon(Icon::Alert, SMALL_ICON, color)).center_y(style.line_height);
    row![mark, styled(sentence, style).color(color)].spacing(TIGHT).into()
}

/// An error that lasts (StatusBanner): a strong sentence, then what Sunday does about it.
pub fn banner<'a, M: 'a>(strong: String, muted: String, action: Option<Element<'a, M>>) -> Element<'a, M> {
    let p = PALETTE;
    let mark = container(icon(Icon::Alert, size::ICON_SIZE, p.danger)).center_y(ts::BODY.line_height);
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

/// A key and what it does, for the line of hints at the bottom of a screen.
pub fn hint<'a, M: 'a>(key: &'a str, does: &'a str) -> Element<'a, M> {
    row![kbd(key, false), styled(does, ts::CAPTION).color(PALETTE.ink_muted)]
        .spacing(sp::S2)
        .align_y(Alignment::Center)
        .into()
}

/// A hairline across a list, between two rows.
pub fn hairline<'a, M: 'a>() -> Element<'a, M> {
    container(space().width(Length::Fill).height(size::BORDER_WIDTH)).style(filled(PALETTE.line, None, 0.0)).into()
}

/// Draws the focus ring around a control, outside it and without moving anything: 2
/// wide, with a gap of 2 (the design's `:focus-visible` outline). iced has no outline.
pub fn focus_ring<'a, M: 'a>(control: impl Into<Element<'a, M>>, corner: f32, focused: bool) -> Element<'a, M> {
    Element::new(FocusRing { control: control.into(), corner, focused })
}

struct FocusRing<'a, M> {
    control: Element<'a, M>,
    corner: f32,
    focused: bool,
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
        if self.focused {
            let out = size::FOCUS_RING_OFFSET + size::FOCUS_RING_WIDTH;
            let quad = renderer::Quad {
                bounds: layout.bounds().expand(out),
                border: Border {
                    color: PALETTE.focus_ring,
                    width: size::FOCUS_RING_WIDTH,
                    radius: (self.corner + out).into(),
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
