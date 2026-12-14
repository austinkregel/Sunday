//! The power menu, which lies over any screen: lock, sleep, restart and switch off. The top
//! bar and the power button open it. The design has none yet, so it is made from the design's
//! list and dialog.

use iced::widget::{column, container, row, space};
use iced::{Alignment, Element, Length};

use crate::Message;
use crate::home::names;
use crate::icons::{Icon, drawn, icon};
use crate::lock::{Menu, Way};
use crate::model::{Control, Model};
use crate::style::tokens::{radius, shadow, size, space as sp, text_style as ts};
use crate::style::{PALETTE, floating, styled};
use crate::widgets::{self, Kind};

pub const POWER: &[u8] = include_bytes!("../icons/power.svg");
const SLEEP: &[u8] = include_bytes!("../icons/sleep.svg");
const WIDTH: f32 = 320.0;

pub fn over<'a>(screen: Element<'a, Message>, menu: &'a Menu, model: &'a Model) -> Element<'a, Message> {
    let panel = match menu {
        Menu::Choose { problem } => choose(problem.as_deref(), model),
        Menu::Sure(way) => sure(*way, model),
    };
    widgets::over(screen, panel, true, Message::Back)
}

fn choose<'a>(problem: Option<&'a str>, model: &'a Model) -> Element<'a, Message> {
    let controls = model.controls();
    let ink = PALETTE.ink;
    let rows = controls.iter().enumerate().map(|(at, control)| {
        let (picture, label) = match control {
            Control::LockNow => (icon(Icon::Lock, size::ICON_SIZE, ink), "Lock"),
            Control::Sleep => (drawn(SLEEP, size::ICON_SIZE, ink), "Sleep"),
            Control::Restart => (icon(Icon::Restart, size::ICON_SIZE, ink), "Restart"),
            Control::PowerOff => (drawn(POWER, size::ICON_SIZE, ink), "Power off"),
            other => unreachable!("{other:?} is not in the power menu"),
        };
        let content = row![picture, styled(label, ts::BODY)].spacing(sp::S3).align_y(Alignment::Center);
        let corners = widgets::row_corners(at, controls.len());
        widgets::list_row(content, size::ROW_HEIGHT, corners, model.focus == Some(*control), Some(Message::Press(*control)))
    });
    let mut content = column![styled("Power", ts::TITLE)].spacing(sp::S4);
    if let Some(problem) = problem {
        content = content.push(widgets::alert(problem, ts::BODY));
    }
    content = content.push(widgets::list(rows));
    content = content.push(row![widgets::hint("Esc", "Close"), space().width(Length::Fill)]);
    container(content).width(WIDTH).padding(sp::S6).style(floating(PALETTE.surface_raised, None, radius::XL, shadow::OVERLAY)).into()
}

/// Asks before what isn't saved is lost.
fn sure<'a>(way: Way, model: &'a Model) -> Element<'a, Message> {
    let press = |label, kind, control| widgets::push(label, kind, model.focus == Some(control), Message::Press(control));
    let (question, anyway) = match way {
        Way::Restart => ("Restart without saving?", "Restart without saving"),
        Way::PowerOff => ("Power off without saving?", "Power off without saving"),
    };
    let unsaved = model.unsaved();
    let mut actions = vec![press("Cancel", Kind::Secondary, Control::Cancel), press(anyway, Kind::Secondary, Control::Anyway)];
    let body = if model.lock.is_open() {
        actions.push(press("Show Rebase", Kind::Primary, Control::ShowSession));
        vec!["Changes in these files are lost:".to_owned(), names(&unsaved)]
    } else {
        // Anybody can read a locked screen.
        let lost = match unsaved.len() {
            1 => "Changes in 1 file are lost.".to_owned(),
            many => format!("Changes in {many} files are lost."),
        };
        vec![lost, "Unlock to see what they are.".to_owned()]
    };
    widgets::dialog(question.to_owned(), body, actions)
}
