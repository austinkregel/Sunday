//! What the screen knows of Bluetooth and its gamepads (Settings › Bluetooth). Part of the model:
//! nothing here waits.

use crate::bluetooth::{Act, Adapter, Command, Event, Handle, Pad, State, Trouble};

#[derive(Debug, Default)]
pub struct Pads {
    handle: Option<Handle>,
    state: Option<State>,
    /// Whether Bluetooth should be on, which the device keeps. Off, until somebody turns it on.
    pub on: bool,
    /// What is being done with a gamepad: one thing at a time.
    doing: Option<Doing>,
    /// What didn't work last.
    problem: Option<String>,
    looking: bool,
}

#[derive(Debug)]
struct Doing {
    act: Act,
    pad: Pad,
    /// Nobody waits for it any more.
    stopped: bool,
}

impl Pads {
    pub fn new(on: bool) -> Pads {
        Pads { on, ..Pads::default() }
    }

    fn send(&self, command: Command) {
        if let Some(handle) = &self.handle {
            handle.send(command);
        }
    }

    /// Returns the gamepad that has just been paired, if somebody waited for it.
    pub fn hear(&mut self, event: Event) -> Option<String> {
        match event {
            Event::Ready(handle) => {
                handle.send(Command::Power(self.on));
                handle.send(Command::Look(self.looking));
                self.handle = Some(handle);
            }
            Event::State(state) => self.state = Some(state),
            Event::Done { act, id, result } => {
                let doing = self.doing.take_if(|doing| doing.act == act && doing.pad.id == id)?;
                if doing.stopped {
                    return None;
                }
                let paired = act == Act::Pair && matches!(result, Ok(()) | Err(Trouble::NotConnected));
                self.problem = result.err().map(|why| sentence(act, &doing.pad.name, why));
                return paired.then_some(id);
            }
        }
        None
    }

    /// The adapter, or why there is none to use.
    pub fn adapter(&self) -> Result<&Adapter, &str> {
        match &self.state {
            Some(State::Here(adapter)) => Ok(adapter),
            Some(State::Unavailable(why)) => Err(why),
            None => Err("Sunday is still looking for the Bluetooth adapter."),
        }
    }

    /// Bluetooth is on, and not only wanted.
    pub fn is_on(&self) -> bool {
        self.on && self.adapter().is_ok_and(|adapter| adapter.on)
    }

    pub fn paired(&self) -> &[Pad] {
        self.adapter().map_or(&[], |adapter| &adapter.paired)
    }

    pub fn found(&self) -> &[Pad] {
        self.adapter().map_or(&[], |adapter| &adapter.found)
    }

    /// What to say went wrong: with the adapter, or else with a gamepad.
    pub fn problem(&self) -> Option<&str> {
        self.adapter().ok().and_then(|adapter| adapter.problem.as_deref()).or(self.problem.as_deref())
    }

    /// What is being done with this one.
    pub fn doing(&self, id: &str) -> Option<Act> {
        self.doing.as_ref().filter(|doing| doing.pad.id == id && !doing.stopped).map(|doing| doing.act)
    }

    pub fn forget_problem(&mut self) {
        self.problem = None;
    }

    pub fn flip(&mut self) {
        self.on = !self.on;
        self.problem = None;
        self.send(Command::Power(self.on));
    }

    pub fn look(&mut self, looking: bool) {
        if std::mem::replace(&mut self.looking, looking) != looking {
            self.send(Command::Look(looking));
        }
    }

    pub fn act(&mut self, act: Act, pad: Pad) {
        if self.doing.is_some() || self.handle.is_none() {
            return;
        }
        self.problem = None;
        self.send(Command::Do(act, pad.id.clone()));
        self.doing = Some(Doing { act, pad, stopped: false });
    }

    /// Nobody waits for a pairing any more.
    pub fn stop_pairing(&mut self) {
        if let Some(doing) = self.doing.as_mut().filter(|doing| doing.act == Act::Pair && !doing.stopped) {
            doing.stopped = true;
            let id = doing.pad.id.clone();
            self.send(Command::Cancel(id));
        }
    }
}

fn sentence(act: Act, name: &str, why: Trouble) -> String {
    match (act, why) {
        (_, Trouble::NotConnected) => format!("{name} is paired, but it didn't connect. Press its PS or Xbox button."),
        (Act::Pair, Trouble::NoAnswer) => format!("{name} didn't pair. Put it in pairing mode again, then choose it."),
        (Act::Connect, Trouble::NoAnswer) => format!("{name} didn't answer. Press its PS or Xbox button, and it connects by itself."),
        (Act::Disconnect | Act::Forget, Trouble::NoAnswer) => format!("Bluetooth couldn't let go of {name}. Try again."),
        (_, Trouble::Other(why)) => format!("That didn't work with {name}: {why}."),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn pad(name: &str) -> Pad {
        Pad { id: format!("/org/bluez/hci0/{name}"), name: name.to_owned(), address: "00:00:5E:00:53:01".to_owned(), connected: false }
    }

    pub fn state(on: bool, paired: &[Pad], found: &[Pad]) -> Event {
        Event::State(State::Here(Adapter { on, problem: None, paired: paired.to_vec(), found: found.to_vec() }))
    }
}
