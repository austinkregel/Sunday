//! Opening a terminal on a machine: a new one, or one that is there already. It is attached
//! to, to see that it is alive and whose it is, and let go of again, so that whatever follows
//! it (`Follower`) can attach to it.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde_json::json;

use super::Place;
use super::remote::{About, Listed, Wish};
use crate::account::Access;
use crate::link::{ConnectError, Link, Mailbox, Next};

/// How long the machine has to answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(20);
/// How long the server has to name a terminal that nobody wants any more.
const NAMED_WITHIN: Duration = Duration::from_secs(2);
const LIST: &str = "open terminals";
/// How much of what a login prints is kept, in bytes, to say why it ended.
const PRINTED_MAX: usize = 2000;

/// Which terminal to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Which {
    /// A new one.
    New,
    /// The one asked for, by its session id, if it is there; else the last one left open by the
    /// same account that isn't another program's to go back to (`kept`); else a new one.
    LeftOpen { asked: Option<String>, kept: BTreeSet<String> },
}

/// A terminal that is open, and left alone.
#[derive(Debug, PartialEq, Eq)]
pub struct Opened {
    pub terminal: Listed,
    /// The last size wished for while it was being opened, which nobody has told it yet.
    pub size: Option<(u16, u16)>,
}

/// The terminal to show, or `None` when the person has changed their mind: a wish to end it
/// or let go of it comes before it is open. What is typed meanwhile is dropped.
pub fn connect(access: &Access, place: &Place, which: &Which, wishes: &Mailbox<Wish>) -> Result<Option<Opened>, String> {
    let host = access.server.host();
    let cookie = access.cookie().ok_or("you are signed out")?;
    let link = match Link::connect(&access.server, &cookie) {
        Ok(link) => link,
        Err(ConnectError::SignedOut) => return Err("you are signed out".to_owned()),
        Err(ConnectError::Failed(why)) => return Err(format!("{host} can't be reached: {why}")),
    };
    let mut opening = Opening { link, place, which, host, left: Vec::new(), step: Step::Listing, held: None, printed: String::new(), size: None };
    let opened = opening.run(wishes);
    // Nobody will look at one that was started for nothing.
    if !matches!(opened, Ok(Some(_)))
        && let Some(Held { listed, ours: true }) = &opening.held
    {
        let _ = opening.link.send("shell_close", json!({ "session": listed.session }));
    }
    opening.link.close();
    opened
}

/// What was asked for and hasn't been answered yet.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Listing,
    Opening,
    LettingGo,
}

struct Held {
    listed: Listed,
    /// It was started here, and not found.
    ours: bool,
}

struct Opening<'a> {
    link: Link,
    place: &'a Place,
    which: &'a Which,
    host: &'a str,
    /// The terminals left open that haven't been tried.
    left: Vec<Listed>,
    step: Step,
    /// The terminal that is being opened.
    held: Option<Held>,
    /// The end of what a terminal started here has printed.
    printed: String,
    /// The last size that was wished for.
    size: Option<(u16, u16)>,
}

impl Opening<'_> {
    fn run(&mut self, wishes: &Mailbox<Wish>) -> Result<Option<Opened>, String> {
        let Opening { place, host, .. } = *self;
        let until = Instant::now() + ANSWER_WITHIN;
        match self.which {
            // There is nothing to look for among the others.
            Which::New => self.take_one()?,
            Which::LeftOpen { .. } => self.link.send("shell_list", json!({ "clientId": place.machine, "requestId": LIST }))?,
        }
        loop {
            let said = match self.link.next(wishes, Some(until))? {
                Next::Said(said) => said,
                Next::Time => {
                    return Err(match self.step {
                        Step::Listing => format!("{} doesn't answer", place.name),
                        Step::Opening => format!("{} didn't open it in time", place.name),
                        Step::LettingGo => format!("{host} doesn't answer"),
                    });
                }
                Next::Woken if self.given_up(wishes) => {
                    self.hear_its_name(wishes)?;
                    return Ok(None);
                }
                Next::Woken => continue,
            };
            let holds = |session: &str| self.held.as_ref().is_some_and(|held| held.listed.session == session);
            match About::read(&said)? {
                About::List { request, terminals } if request == LIST && self.step == Step::Listing => {
                    self.left = terminals?;
                    self.take_one()?;
                }
                About::Started { session, machine, user } if machine == place.machine => {
                    self.hold_new(session);
                    if user.as_deref() != Some(&place.user) {
                        // It ignored the account, so this is a shell of the agent's own, as root.
                        return Err(format!("{host} can't open login terminals; it needs an update"));
                    }
                }
                About::Attached { session, user, .. } if holds(&session) => {
                    if user != place.user {
                        return Err(format!("{} opened a terminal for {user}", place.name));
                    }
                    // The next program attaches to it again. The machine has to be told before
                    // that, so the answer is waited for.
                    self.link.send("shell_detach", json!({ "session": session }))?;
                    self.step = Step::LettingGo;
                }
                About::Output { session, data, .. } if holds(&session) => {
                    self.printed.push_str(&data);
                    let too_much = self.printed.len().saturating_sub(PRINTED_MAX);
                    self.printed.drain(..self.printed.ceil_char_boundary(too_much));
                }
                About::Detached { session, reason } if holds(&session) => {
                    if self.step != Step::LettingGo {
                        return Err(reason);
                    }
                    let held = self.held.take().expect("it was just looked at");
                    return Ok((!self.given_up(wishes)).then_some(Opened { terminal: held.listed, size: self.size }));
                }
                About::Closed { session, reason } if holds(&session) => {
                    let held = self.held.take().expect("it was just looked at");
                    if held.ours {
                        let why = last_line(&self.printed).unwrap_or(reason);
                        return Err(format!("{} ended the login at once: {why}", place.name));
                    }
                    // The machine keeps one that has ended for a while, for someone to see how.
                    log::info!("the terminal opened at {} has ended: {reason}", at(held.listed.started));
                    self.take_one()?;
                }
                About::Refused { message, .. } => return Err(message),
                About::Forbidden(why) => return Err(why),
                _ => {}
            }
        }
    }

    /// True if a wish says that the person doesn't want the terminal any more. Sizes are kept
    /// for the one that is opened, and typing is dropped.
    fn given_up(&mut self, wishes: &Mailbox<Wish>) -> bool {
        while let Some(wish) = wishes.take() {
            match wish {
                Wish::Type(_) => {}
                Wish::Size { cols, rows } => self.size = Some((cols, rows)),
                Wish::End | Wish::LetGo => return true,
            }
        }
        false
    }

    /// A terminal that was asked for can only be closed once the server has named it.
    fn hear_its_name(&mut self, wishes: &Mailbox<Wish>) -> Result<(), String> {
        let until = Instant::now() + NAMED_WITHIN;
        while self.step == Step::Opening && self.held.is_none() {
            let said = match self.link.next(wishes, Some(until))? {
                Next::Said(said) => said,
                Next::Woken => {
                    wishes.take();
                    continue;
                }
                Next::Time => break,
            };
            match About::read(&said)? {
                About::Started { session, machine, .. } if machine == self.place.machine => self.hold_new(session),
                About::Refused { .. } | About::Forbidden(_) => break,
                _ => {}
            }
        }
        Ok(())
    }

    fn hold_new(&mut self, session: String) {
        let listed = Listed { session, user: self.place.user.clone(), started: Timestamp::now().as_millisecond() };
        self.held = Some(Held { listed, ours: true });
    }

    /// Asks for the next terminal that was left open and is wanted, or for a new one.
    fn take_one(&mut self) -> Result<(), String> {
        let Opening { place, which, .. } = *self;
        self.step = Step::Opening;
        self.printed.clear();
        match left_open(&mut self.left, &place.user, which) {
            Some(listed) => {
                log::info!("going back to the terminal opened at {}", at(listed.started));
                self.link.send("shell_attach", json!({ "clientId": place.machine, "session": listed.session, "offset": 0 }))?;
                self.held = Some(Held { listed, ours: false });
                Ok(())
            }
            None => self.link.send("shell_start", json!({ "clientId": place.machine, "user": place.user })),
        }
    }
}

/// The last line with words in it, without what is meant for a terminal.
fn last_line(printed: &str) -> Option<String> {
    let words = |line: &str| line.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_owned();
    printed.lines().rev().map(words).find(|line| !line.is_empty())
}

/// The terminal that is wanted among those left open, taken out: the one asked for, or else the
/// last one the account opened.
fn left_open(terminals: &mut Vec<Listed>, user: &str, which: &Which) -> Option<Listed> {
    let named = |session: &str| terminals.iter().position(|t| t.session == session);
    let found = match which {
        Which::New => None,
        Which::LeftOpen { asked, kept } => {
            let is_free = |it: &Listed| it.user == user && !kept.contains(&it.session);
            let last = || (0..terminals.len()).filter(|at| is_free(&terminals[*at])).max_by_key(|at| terminals[*at].started);
            asked.as_deref().and_then(named).or_else(last)
        }
    };
    found.map(|at| terminals.swap_remove(at))
}

fn at(milliseconds: i64) -> Timestamp {
    Timestamp::from_millisecond(milliseconds).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_one_left_open() {
        let listed = |session: &str, user: &str, started| Listed { session: session.into(), user: user.into(), started };
        let there = || vec![listed("a", "ada", 1), listed("b", "ada", 2), listed("c", "root", 3)];
        let asked = |asked: Option<&str>| Which::LeftOpen { asked: asked.map(str::to_owned), kept: BTreeSet::new() };
        let found = |user: &str, which| left_open(&mut there(), user, &which).map(|t| t.session);
        assert_eq!(found("ada", asked(None)).as_deref(), Some("b"));
        assert_eq!(found("ada", asked(Some("a"))).as_deref(), Some("a"));
        assert_eq!(found("ada", asked(Some("gone"))).as_deref(), Some("b"));
        assert_eq!(found("sam", asked(None)), None);
        // A new one is wanted, whatever is there.
        assert_eq!(found("ada", Which::New), None);
    }

    #[test]
    fn leaves_alone_what_another_program_goes_back_to() {
        let listed = |session: &str, started| Listed { session: session.into(), user: "ada".into(), started };
        let found = |asked: Option<&str>, kept: &[&str]| {
            let which = Which::LeftOpen { asked: asked.map(str::to_owned), kept: kept.iter().map(|it| (*it).to_owned()).collect() };
            left_open(&mut vec![listed("a", 1), listed("b", 2)], "ada", &which).map(|t| t.session)
        };
        assert_eq!(found(None, &["b"]).as_deref(), Some("a"));
        assert_eq!(found(None, &["a", "b"]), None);
        // Whoever names one knows it.
        assert_eq!(found(Some("b"), &["b"]).as_deref(), Some("b"));
    }

    #[test]
    fn finds_the_last_words() {
        assert_eq!(last_line("one\r\n  \u{7}two words \r\n\r\n").as_deref(), Some("two words"));
        assert_eq!(last_line(" \r\n"), None);
    }
}
