//! Controllers that Windows offers as XInput: Xbox ones, most others for PCs, and guitars.
//!
//! A thread of its own looks at them, because nothing tells a program about a pressed button. It
//! only sends what happens while the window is in front: the same controller plays the game.

use eframe::egui::Context;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// Named by place, because the letters differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    South,
    East,
    West,
    North,
    LeftBumper,
    RightBumper,
    LeftTrigger,
    RightTrigger,
    Start,
}

impl Button {
    const ALL: [Self; 13] = [
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::South,
        Self::East,
        Self::West,
        Self::North,
        Self::LeftBumper,
        Self::RightBumper,
        Self::LeftTrigger,
        Self::RightTrigger,
        Self::Start,
    ];

    pub fn is_direction(self) -> bool {
        matches!(self, Self::Up | Self::Down | Self::Left | Self::Right)
    }

    fn bit(self) -> u16 {
        1 << self as u16
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Controller,
    /// Has frets for buttons, and a strum bar that only goes up and down.
    Guitar,
}

const AWAKE: Duration = Duration::from_millis(8);
const ASLEEP: Duration = Duration::from_millis(200);
/// Asking for a controller that is not there takes long.
const LOOK_FOR_NEW: Duration = Duration::from_secs(2);
const FIRST_REPEAT: Duration = Duration::from_millis(380);
const REPEAT: Duration = Duration::from_millis(90);

#[derive(Default)]
struct Shared {
    /// 0 for none, else one more than the kind.
    kind: AtomicU8,
    /// How far the stick for scrolling is pushed down, from -1 to 1, as the bits of a float.
    stick: AtomicU32,
    is_in_front: AtomicBool,
}

/// The thread ends when this is dropped.
pub struct Pads {
    sender: Sender<Button>,
    presses: Receiver<Button>,
    shared: Arc<Shared>,
}

impl Pads {
    /// Without `context` nothing is read, as in tests, where only [`Pads::press`] counts.
    pub fn new(context: Option<Context>) -> Self {
        let (sender, presses) = channel();
        let shared = Arc::<Shared>::default();
        if let Some(context) = context {
            let (weak, sender) = (Arc::downgrade(&shared), sender.clone());
            std::thread::spawn(move || follow(&weak, &sender, &context));
        }
        Self {
            sender,
            presses,
            shared,
        }
    }

    /// As if somebody pressed it.
    pub fn press(&self, button: Button) {
        let _ = self.sender.send(button);
    }

    pub fn plug_in(&self, kind: Kind) {
        self.shared.kind.store(kind as u8 + 1, Ordering::Relaxed);
    }

    pub fn next(&self) -> Option<Button> {
        self.presses.try_recv().ok()
    }

    /// The kind of the controller used last, if there is one.
    pub fn kind(&self) -> Option<Kind> {
        match self.shared.kind.load(Ordering::Relaxed) {
            0 => None,
            1 => Some(Kind::Controller),
            _ => Some(Kind::Guitar),
        }
    }

    pub fn stick(&self) -> f32 {
        f32::from_bits(self.shared.stick.load(Ordering::Relaxed))
    }

    pub fn set_in_front(&self, is_in_front: bool) {
        self.shared
            .is_in_front
            .store(is_in_front, Ordering::Relaxed);
    }
}

/// What is held down on one controller.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Held {
    buttons: u16,
    stick: f32,
}

fn follow(shared: &Weak<Shared>, sender: &Sender<Button>, context: &Context) {
    let start = Instant::now();
    let mut slots: [Option<Kind>; 4] = [None; 4];
    let mut held = [Held::default(); 4];
    let mut next_look = Duration::ZERO;
    let mut finger = Finger::default();
    loop {
        // The window is gone.
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let now = start.elapsed();
        let looks_for_new = now >= next_look;
        if looks_for_new {
            next_look = now + LOOK_FOR_NEW;
        }
        let before = shared.kind.load(Ordering::Relaxed);
        let mut used = None;
        for (index, slot) in slots.iter_mut().enumerate() {
            if slot.is_none() && !looks_for_new {
                continue;
            }
            let (kind, new) = match system::read(index, *slot, held[index].buttons) {
                Some((kind, new)) => (Some(kind), new),
                None => (None, Held::default()),
            };
            if new.buttons != held[index].buttons && new.buttons != 0 {
                used = kind;
            }
            (*slot, held[index]) = (kind, new);
        }
        let known = |kind: Option<Kind>| kind.map_or(0, |kind| kind as u8 + 1);
        let is_there = slots.iter().any(|slot| known(*slot) == before);
        let kind = match used {
            Some(kind) => known(Some(kind)),
            None if before != 0 && is_there => before,
            None => known(slots.iter().copied().flatten().next()),
        };
        shared.kind.store(kind, Ordering::Relaxed);

        let is_in_front = shared.is_in_front.load(Ordering::Relaxed);
        let buttons = held.iter().fold(0, |all, held| all | held.buttons);
        let pressed = finger.follow(now, buttons, is_in_front);
        let stick = held.iter().map(|held| held.stick);
        let stick = stick.max_by(|a, b| a.abs().total_cmp(&b.abs()));
        let stick = stick.filter(|_| is_in_front).unwrap_or_default();
        shared.stick.store(stick.to_bits(), Ordering::Relaxed);
        if pressed.is_some() || stick != 0.0 || kind != before {
            if let Some(button) = pressed {
                let _ = sender.send(button);
            }
            context.request_repaint();
        }
        drop(shared);
        std::thread::sleep(if is_in_front { AWAKE } else { ASLEEP });
    }
}

/// Turns what is held down into single presses, and repeats a direction that stays down.
#[derive(Debug, Default)]
struct Finger {
    buttons: u16,
    repeat: Option<(Button, Duration)>,
}

impl Finger {
    fn follow(&mut self, now: Duration, buttons: u16, is_in_front: bool) -> Option<Button> {
        let new = buttons & !self.buttons;
        self.buttons = buttons;
        if !is_in_front {
            // What was pressed elsewhere must not go on here.
            self.repeat = None;
            return None;
        }
        let first = Button::ALL
            .into_iter()
            .find(|button| new & button.bit() != 0);
        if let Some(button) = first {
            // Two at the same moment are a slip, except for the ones that come one frame later.
            self.repeat = button
                .is_direction()
                .then_some((button, now + FIRST_REPEAT));
            return Some(button);
        }
        let (button, time) = self.repeat?;
        if buttons & button.bit() == 0 {
            self.repeat = None;
            return None;
        }
        (now >= time).then(|| {
            self.repeat = Some((button, now + REPEAT));
            button
        })
    }
}

/// A stick as a direction. It has to come back further than it had to go, so that it does not
/// flicker at the border.
fn leaning(x: f32, y: f32, before: u16) -> Option<Button> {
    let (button, far) = if x.abs() > y.abs() {
        (if x > 0.0 { Button::Right } else { Button::Left }, x.abs())
    } else {
        (if y > 0.0 { Button::Up } else { Button::Down }, y.abs())
    };
    let border = if before & button.bit() != 0 { 0.4 } else { 0.6 };
    (far > border).then_some(button)
}

#[cfg(windows)]
mod system {
    use super::{Button, Held, Kind, leaning};
    use windows_sys::Win32::UI::Input::XboxController::{
        XINPUT_CAPABILITIES, XINPUT_DEVSUBTYPE_GUITAR, XINPUT_DEVSUBTYPE_GUITAR_ALTERNATE,
        XINPUT_DEVSUBTYPE_GUITAR_BASS, XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B,
        XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
        XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_RIGHT_SHOULDER,
        XINPUT_GAMEPAD_START, XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE,
        XInputGetCapabilities, XInputGetState,
    };

    const TRIGGER: u8 = 60;
    const STICK: f32 = 0.25;

    /// `None` if there is no controller with this number. `known` is what it was the last time.
    pub fn read(index: usize, known: Option<Kind>, before: u16) -> Option<(Kind, Held)> {
        let mut state = XINPUT_STATE::default();
        // SAFETY: the call only writes into `state`.
        if unsafe { XInputGetState(index as u32, &mut state) } != 0 {
            return None;
        }
        let kind = known.unwrap_or_else(|| kind(index as u32));
        Some((kind, held(&state.Gamepad, kind, before)))
    }

    fn kind(index: u32) -> Kind {
        let mut found = XINPUT_CAPABILITIES::default();
        // SAFETY: the call only writes into `found`.
        let is_known = unsafe { XInputGetCapabilities(index, 0, &mut found) } == 0;
        match found.SubType {
            XINPUT_DEVSUBTYPE_GUITAR
            | XINPUT_DEVSUBTYPE_GUITAR_ALTERNATE
            | XINPUT_DEVSUBTYPE_GUITAR_BASS
                if is_known =>
            {
                Kind::Guitar
            }
            _ => Kind::Controller,
        }
    }

    pub fn held(pad: &XINPUT_GAMEPAD, kind: Kind, before: u16) -> Held {
        let map = [
            (XINPUT_GAMEPAD_DPAD_UP, Button::Up),
            (XINPUT_GAMEPAD_DPAD_DOWN, Button::Down),
            (XINPUT_GAMEPAD_DPAD_LEFT, Button::Left),
            (XINPUT_GAMEPAD_DPAD_RIGHT, Button::Right),
            (XINPUT_GAMEPAD_A, Button::South),
            (XINPUT_GAMEPAD_B, Button::East),
            (XINPUT_GAMEPAD_X, Button::West),
            (XINPUT_GAMEPAD_Y, Button::North),
            (XINPUT_GAMEPAD_LEFT_SHOULDER, Button::LeftBumper),
            (XINPUT_GAMEPAD_RIGHT_SHOULDER, Button::RightBumper),
            (XINPUT_GAMEPAD_START, Button::Start),
        ];
        let mut buttons = map
            .iter()
            .filter(|(flag, _)| pad.wButtons & flag != 0)
            .fold(0, |all, (_, button)| all | button.bit());
        // On a guitar these are the whammy bar and how it is held.
        if kind == Kind::Guitar {
            return Held {
                buttons,
                stick: 0.0,
            };
        }
        for (value, button) in [
            (pad.bLeftTrigger, Button::LeftTrigger),
            (pad.bRightTrigger, Button::RightTrigger),
        ] {
            if value > TRIGGER {
                buttons |= button.bit();
            }
        }
        let part = |value: i16| f32::from(value) / 32768.0;
        let lean = leaning(part(pad.sThumbLX), part(pad.sThumbLY), before);
        buttons |= lean.map_or(0, Button::bit);
        let stick = -part(pad.sThumbRY);
        let past = (stick.abs() - STICK).max(0.0) / (1.0 - STICK);
        Held {
            buttons,
            stick: past * stick.signum(),
        }
    }
}

#[cfg(not(windows))]
mod system {
    use super::{Held, Kind};

    pub fn read(_: usize, _: Option<Kind>, _: u16) -> Option<(Kind, Held)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    #[test]
    fn only_directions_repeat() {
        let mut finger = Finger::default();
        let down = Button::Down.bit();
        assert_eq!(finger.follow(at(0), down, true), Some(Button::Down));
        assert_eq!(finger.follow(at(100), down, true), None);
        assert_eq!(finger.follow(at(380), down, true), Some(Button::Down));
        assert_eq!(finger.follow(at(400), down, true), None);
        assert_eq!(finger.follow(at(470), down, true), Some(Button::Down));
        assert_eq!(finger.follow(at(480), 0, true), None);
        assert_eq!(finger.follow(at(900), 0, true), None);

        let south = Button::South.bit();
        assert_eq!(finger.follow(at(1000), south, true), Some(Button::South));
        assert_eq!(finger.follow(at(3000), south, true), None);
    }

    /// The controller also plays the game.
    #[test]
    fn nothing_happens_behind_another_window() {
        let mut finger = Finger::default();
        let south = Button::South.bit();
        assert_eq!(finger.follow(at(0), south, false), None);
        assert_eq!(finger.follow(at(10), south, true), None, "still held down");
        assert_eq!(finger.follow(at(20), 0, true), None);
        assert_eq!(finger.follow(at(30), south, true), Some(Button::South));
    }

    #[test]
    fn a_stick_needs_a_clear_direction() {
        assert_eq!(leaning(0.3, 0.2, 0), None);
        assert_eq!(leaning(0.9, 0.2, 0), Some(Button::Right));
        assert_eq!(leaning(-0.2, -0.9, 0), Some(Button::Down));
        assert_eq!(leaning(0.5, 0.0, 0), None);
        assert_eq!(leaning(0.5, 0.0, Button::Right.bit()), Some(Button::Right));
    }

    #[cfg(windows)]
    #[test]
    fn a_guitar_does_not_scroll_by_how_it_is_held() {
        use windows_sys::Win32::UI::Input::XboxController::{XINPUT_GAMEPAD, XINPUT_GAMEPAD_A};
        let pad = XINPUT_GAMEPAD {
            wButtons: XINPUT_GAMEPAD_A,
            sThumbRY: -32768,
            sThumbLX: 32767,
            bLeftTrigger: 255,
            ..XINPUT_GAMEPAD::default()
        };
        let guitar = system::held(&pad, Kind::Guitar, 0);
        assert_eq!((guitar.buttons, guitar.stick), (Button::South.bit(), 0.0));
        let other = system::held(&pad, Kind::Controller, 0);
        assert_eq!(other.stick, 1.0);
        let all = Button::South.bit() | Button::Right.bit() | Button::LeftTrigger.bit();
        assert_eq!(other.buttons, all);
    }
}
