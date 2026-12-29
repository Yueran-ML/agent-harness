//! The pointer on a view: where it is on the picture, as the window's pixels are laid over it.
//!
//! A view takes no input unless it is asked to ([`crate::View::take_pointer`]): its window is
//! disabled and lets the clicks of the user through to the page beneath it. While it takes the
//! pointer, its window is enabled and is the target of the mouse, and each press, move and release
//! of a button over it (or, once a button is pressed over it, anywhere, as the window captures the
//! mouse until the button is released) is reported ([`crate::Event::Pointer`]), with the place on
//! the picture that it is over and the keys held, for the tools of the page that are used on the
//! picture: the pickers of colour, the line of a wipe, the windows.
//!
//! A pen or a touch on it is reported as the mouse is, its contact the left button, with what the
//! pen tells of itself at each place ([`Pen`]): every place that the system put together into one
//! message of a move, oldest first, so that a tool of the engine that paints follows the pen as
//! closely as it was read.
//!
//! On macOS the view is a layer that the desktop's process shows over its page, and no event of
//! the system reaches the engine: the page itself sees what the pointer does over the view, and
//! tells it ([`crate::View::input`], [`FROM_PAGE`]) while the view takes the pointer. The view
//! follows what it is told as the window of a view follows the mouse on Windows (`Followed`),
//! and reports it alike.

/// Whether what the pointer does on a view is told to it by the page that it lies over
/// ([`crate::View::input`]), rather than read by a window of its own: on macOS, where the view is
/// a layer shown by the desktop's process, which no event of the system reaches.
pub const FROM_PAGE: bool = cfg!(target_os = "macos");

/// Current logical mouse buttons, sampled once. Unsupported platforms have no snapshot.
/// The bits match [`Pointer::buttons`]; this neither captures nor dispatches input.
#[must_use]
pub fn held_buttons() -> Option<u8> {
    #[cfg(windows)]
    {
        Some(crate::native::held_buttons())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// What the pointer did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    /// A button was pressed.
    Down,
    /// It moved.
    Move,
    /// The pointer left the viewer while no drag was captured.
    Leave,
    /// A pen took over a touch. Externally this is a cancellation.
    Discard,
    /// The vertical wheel turned; its signed native delta is retained.
    Wheel,
    /// A button was released.
    Up,
    /// The window lost the mouse while a button was held (another window took it): the drag
    /// ends where it was, as if the button were released.
    Cancel,
}

impl PointerKind {
    /// Its name, as it is written.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Down => "down",
            Self::Move => "move",
            Self::Wheel => "wheel",
            Self::Up => "up",
            Self::Cancel | Self::Discard => "cancel",
            Self::Leave => "leave",
        }
    }
}

/// A button of the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    /// Its name, as it is written.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
        }
    }
}

/// What a pen tells of itself at a place, beside the place: how hard it presses, how it leans,
/// and which of its ends and buttons are used. A touch is a pen that presses fully and stands
/// upright ([`Pen::TOUCH`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
    /// How hard it presses, from 0 to 1; 1 where the pen tells no pressure.
    pub pressure: f32,
    /// How far it leans from upright, in degrees from -90 to 90: to the right along x, toward
    /// the user along y; 0 where the pen tells none.
    pub tilt: [f32; 2],
    /// Whether it is the eraser that is used: the pen turned over, or its eraser button held.
    pub eraser: bool,
    /// Whether its barrel button is held.
    pub barrel: bool,
}

impl Pen {
    /// A finger: pressed fully, upright, with no eraser and no button.
    pub const TOUCH: Pen = Pen {
        pressure: 1.0,
        tilt: [0.0; 2],
        eraser: false,
        barrel: false,
    };
}

/// What the pointer did on a view, where, and with what held.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the keys held, and whether it is on the picture, as the system tells them"
)]
pub struct Pointer {
    pub kind: PointerKind,
    /// The button pressed or released; none for a move or wheel.
    pub button: Option<Button>,
    /// The buttons held once it was done, a bit each: 1 left, 2 right, 4 middle.
    pub buttons: u8,
    /// Signed native wheel units (120 per detent), zero for other messages.
    pub delta: i16,
    /// One for an ordinary down, two for the system's double-click down, zero otherwise.
    pub clicks: u8,
    /// A middle-button gesture has visited a different device pixel, even if it returned.
    pub middle_moved: bool,
    /// Where it is on the picture shown, in pixels of the frame drawn from its top left corner
    /// (of the picture turned as it is shown), the centre of the first pixel at 0.5; none where
    /// no picture is drawn.
    pub picture: Option<(f64, f64)>,
    /// Captured under the same state lock as `picture`, for native tools bound to a frame.
    /// Kept inside the engine; the current pointer protocol does not serialize it.
    pub presentation: Option<crate::Presentation>,
    /// Whether it is over the picture, not over the black bars about it or beyond the window.
    pub inside: bool,
    /// Where it is in the window, in device pixels from its top left corner.
    pub window: (i32, i32),
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// What the pen told, where a pen did it (or a touch, as a pen that presses fully): its
    /// contact is the left button. None for the mouse.
    pub pen: Option<Pen>,
}

/// What the pointer did on a view, as the page that the view lies over tells it
/// ([`crate::View::input`]): what a [`Pointer`] says, but where it is on the picture, which the
/// view finds, and the gesture of the middle button, which it follows.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the keys held, as the page tells them"
)]
pub struct Input {
    pub kind: PointerKind,
    /// The button pressed or released; none for a move, a wheel or a cancel.
    pub button: Option<Button>,
    /// The buttons held once it was done, a bit each: 1 left, 2 right, 4 middle.
    pub buttons: u8,
    /// Where it is in the view, in device pixels from its top left corner.
    pub window: (i32, i32),
    /// Signed wheel units (120 per detent, as on Windows), for a wheel.
    pub delta: i16,
    /// Two for the press that makes a double click, one for another press.
    pub clicks: u8,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// What the pen told, where a pen did it (or a touch): its contact is the left button.
    pub pen: Option<Pen>,
}

/// The bit of a button in [`Pointer::buttons`].
fn bit(button: Button) -> u8 {
    match button {
        Button::Left => 1,
        Button::Right => 2,
        Button::Middle => 4,
    }
}

/// What a view whose pointer the page tells follows of it, as the window of a view follows the
/// mouse on Windows: a press on the view captures the pointer until it is released, a release of
/// a button pressed elsewhere is not the view's, and a press whose release came while the view
/// did not take the pointer is released once it takes it again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Followed {
    /// The buttons pressed on the view while it took the pointer, and not released since.
    held: u8,
    /// Those that were held when the view let the pointer go: their release is still the view's.
    pending: u8,
    /// Whether the view took the pointer again, holding some of `pending`, and was told nothing
    /// since: those of them that are no longer held were released while it did not take it.
    retaken: bool,
    /// Where the middle button was pressed, while it is held.
    middle_origin: Option<(i32, i32)>,
    /// Whether the gesture of the middle button visited another pixel, even if it came back.
    middle_moved: bool,
    /// The buttons held, as the page last told them while the view took the pointer.
    told: u8,
}

impl Followed {
    /// The view lets the pointer go: a button held on it is released elsewhere, or on it once
    /// it takes the pointer again.
    pub(crate) fn retire(&mut self) {
        self.pending |= self.held;
        self.held = 0;
        self.middle_origin = None;
        self.middle_moved = false;
    }

    /// The view takes the pointer again.
    pub(crate) fn retake(&mut self) {
        self.retaken = self.pending != 0;
    }

    /// The buttons held, as the page last told them.
    pub(crate) fn buttons(&self) -> u8 {
        self.told
    }

    /// What the view reports of `input`, told while it takes the pointer: each [`Pointer`] in
    /// turn, not yet laid on the picture. A release of a button that was let go while the view did
    /// not take the pointer is reported first, where it is told now.
    pub(crate) fn told(&mut self, input: &Input) -> Vec<Pointer> {
        let buttons = input.buttons & 7;
        self.told = buttons;
        let at = |kind, button, middle_moved| Pointer {
            kind,
            button,
            buttons,
            delta: 0,
            clicks: 0,
            middle_moved,
            picture: None,
            presentation: None,
            inside: false,
            window: input.window,
            shift: input.shift,
            ctrl: input.ctrl,
            alt: input.alt,
            pen: input.pen,
        };
        let mut reported = Vec::new();
        if std::mem::take(&mut self.retaken) {
            let released = self.pending & !buttons;
            self.pending &= buttons;
            for button in [Button::Left, Button::Right, Button::Middle] {
                if released & bit(button) != 0 {
                    reported.push(at(PointerKind::Up, Some(button), false));
                }
            }
        }
        if self
            .middle_origin
            .is_some_and(|origin| origin != input.window)
        {
            self.middle_moved = true;
        }
        let (kind, button) = match (input.kind, input.button) {
            (PointerKind::Down, Some(button)) => {
                self.pending &= !bit(button);
                if button == Button::Middle {
                    self.middle_origin = Some(input.window);
                    self.middle_moved = false;
                }
                self.held |= bit(button);
                (PointerKind::Down, Some(button))
            }
            (PointerKind::Up, Some(button)) => {
                let ours = (self.held | self.pending) & bit(button) != 0;
                self.held &= !bit(button);
                self.pending &= !bit(button);
                if !ours {
                    // Pressed elsewhere, released here: not a gesture of the view's.
                    return reported;
                }
                (PointerKind::Up, Some(button))
            }
            // A press or a release names its button.
            (PointerKind::Down | PointerKind::Up, None) => return reported,
            (PointerKind::Cancel, _) => {
                // The page lost the pointer while a button was held: the drag ends where it was,
                // with nothing held, as on Windows once another window takes the mouse.
                let held = std::mem::take(&mut self.held);
                let middle_moved = std::mem::take(&mut self.middle_moved);
                self.middle_origin = None;
                if held != 0 {
                    reported.push(Pointer {
                        buttons: 0,
                        shift: false,
                        ctrl: false,
                        alt: false,
                        ..at(PointerKind::Cancel, None, middle_moved)
                    });
                }
                return reported;
            }
            (kind, _) => (kind, None),
        };
        self.pending &= buttons;
        reported.push(Pointer {
            delta: if kind == PointerKind::Wheel {
                input.delta
            } else {
                0
            },
            clicks: if kind == PointerKind::Down {
                input.clicks.clamp(1, 2)
            } else {
                0
            },
            ..at(kind, button, self.middle_moved)
        });
        if kind == PointerKind::Up && button == Some(Button::Middle) {
            self.middle_origin = None;
            self.middle_moved = false;
        }
        reported
    }
}

/// Where a point of a window of `window` pixels is on a frame of `frame` pixels (as it is shown,
/// turned) drawn into it as [`crate::letterbox`] lays it, and whether it is on it: none where
/// nothing is drawn. Points of the window are read at the centres of its pixels.
#[must_use]
pub fn on_picture(
    window: (u32, u32),
    frame: (u32, u32),
    point: (i32, i32),
) -> Option<((f64, f64), bool)> {
    Some(
        crate::Viewport::Fit
            .map(window, frame, 0)?
            .on_picture(point),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the page tells of the mouse: `kind` of `button` at `window`, with `buttons` held.
    fn mouse(kind: PointerKind, button: Option<Button>, buttons: u8, window: (i32, i32)) -> Input {
        Input {
            kind,
            button,
            buttons,
            window,
            delta: 0,
            clicks: u8::from(kind == PointerKind::Down),
            shift: false,
            ctrl: false,
            alt: false,
            pen: None,
        }
    }

    /// What is reported of each of `told`, in turn: its kind, button and buttons.
    fn reported(followed: &mut Followed, told: &[Input]) -> Vec<(PointerKind, Option<Button>, u8)> {
        told.iter()
            .flat_map(|input| followed.told(input))
            .map(|pointer| (pointer.kind, pointer.button, pointer.buttons))
            .collect()
    }

    #[test]
    fn a_press_on_the_view_is_followed_until_it_is_released() {
        use Button::{Left, Right};
        use PointerKind::{Down, Move, Up};
        let mut followed = Followed::default();
        assert_eq!(
            reported(
                &mut followed,
                &[
                    mouse(Down, Some(Left), 1, (5, 5)),
                    mouse(Move, None, 1, (9, 5)),
                    mouse(Down, Some(Right), 3, (9, 5)),
                    mouse(Up, Some(Left), 2, (9, 6)),
                    mouse(Up, Some(Right), 0, (9, 6)),
                ]
            ),
            [
                (Down, Some(Left), 1),
                (Move, None, 1),
                (Down, Some(Right), 3),
                (Up, Some(Left), 2),
                (Up, Some(Right), 0),
            ]
        );
        assert_eq!(followed, Followed::default());
    }

    #[test]
    fn a_release_of_a_button_pressed_elsewhere_is_not_the_views() {
        use PointerKind::{Move, Up};
        let mut followed = Followed::default();
        assert_eq!(
            reported(
                &mut followed,
                &[
                    mouse(Move, None, 1, (1, 1)),
                    mouse(Up, Some(Button::Left), 0, (1, 1)),
                    mouse(Move, None, 0, (2, 1)),
                ]
            ),
            [(Move, None, 1), (Move, None, 0)]
        );
        // Nor is a press or a release that names no button.
        assert_eq!(
            followed.told(&mouse(PointerKind::Down, None, 1, (2, 1))),
            []
        );
    }

    #[test]
    fn a_press_held_as_the_pointer_is_let_go_is_released_once_it_is_taken_again() {
        use Button::{Left, Middle};
        use PointerKind::{Down, Move, Up};
        // Released while the view took the pointer again: reported as it comes.
        let mut followed = Followed::default();
        followed.told(&mouse(Down, Some(Left), 1, (3, 3)));
        followed.retire();
        followed.retake();
        assert_eq!(
            reported(
                &mut followed,
                &[
                    mouse(Move, None, 1, (4, 3)),
                    mouse(Up, Some(Left), 0, (4, 3))
                ]
            ),
            [(Move, None, 1), (Up, Some(Left), 0)]
        );
        // Released while it did not take it: reported before the first thing told since.
        followed.told(&mouse(Down, Some(Left), 1, (3, 3)));
        followed.told(&mouse(Down, Some(Middle), 5, (3, 3)));
        followed.retire();
        followed.retake();
        assert_eq!(
            reported(&mut followed, &[mouse(Move, None, 4, (6, 3))]),
            [(Up, Some(Left), 4), (Move, None, 4)]
        );
        // The middle button, still held, is released once it is.
        assert_eq!(
            reported(&mut followed, &[mouse(Up, Some(Middle), 0, (6, 3))]),
            [(Up, Some(Middle), 0)]
        );
        assert_eq!(followed.pending, 0);
        // Still held as the pointer is taken again, and then no longer held with no release told
        // (it went elsewhere): forgotten, as on Windows.
        followed.told(&mouse(Down, Some(Left), 1, (3, 3)));
        followed.retire();
        followed.retake();
        assert_eq!(
            reported(
                &mut followed,
                &[mouse(Move, None, 1, (3, 4)), mouse(Move, None, 0, (3, 5))]
            ),
            [(Move, None, 1), (Move, None, 0)]
        );
        assert_eq!(followed.pending, 0);
    }

    #[test]
    fn the_middle_button_says_whether_its_gesture_moved() {
        use PointerKind::{Down, Move, Up};
        let middle = Some(Button::Middle);
        let mut followed = Followed::default();
        let moved = |followed: &mut Followed, input: Input| {
            followed
                .told(&input)
                .iter()
                .map(|pointer| pointer.middle_moved)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            moved(&mut followed, mouse(Down, middle, 4, (10, 10))),
            [false]
        );
        assert_eq!(
            moved(&mut followed, mouse(Move, None, 4, (10, 10))),
            [false]
        );
        assert_eq!(moved(&mut followed, mouse(Move, None, 4, (11, 10))), [true]);
        // Back where it began, it has still moved, until the button is released.
        assert_eq!(moved(&mut followed, mouse(Up, middle, 0, (10, 10))), [true]);
        assert_eq!(
            moved(&mut followed, mouse(Move, None, 0, (12, 10))),
            [false]
        );
    }

    #[test]
    fn a_cancel_ends_a_drag_with_nothing_held_and_is_nothing_without_one() {
        use PointerKind::{Cancel, Down};
        let mut followed = Followed::default();
        assert_eq!(followed.told(&mouse(Cancel, None, 0, (1, 1))), []);
        followed.told(&mouse(Down, Some(Button::Left), 1, (1, 1)));
        let canceled = followed.told(&Input {
            shift: true,
            ..mouse(Cancel, None, 1, (7, 8))
        });
        assert_eq!(canceled.len(), 1);
        assert_eq!(canceled[0].kind, Cancel);
        assert_eq!(canceled[0].button, None);
        assert_eq!(canceled[0].buttons, 0);
        assert!(!canceled[0].shift);
        assert_eq!(canceled[0].window, (7, 8));
        assert_eq!(followed.told(&mouse(Cancel, None, 0, (1, 1))), []);
    }

    #[test]
    fn a_wheel_keeps_its_delta_and_a_press_counts_its_clicks() {
        use PointerKind::{Down, Move, Wheel};
        let mut followed = Followed::default();
        let wheel = followed.told(&Input {
            delta: -240,
            clicks: 2,
            ..mouse(Wheel, Some(Button::Left), 0, (1, 1))
        });
        assert_eq!(
            (wheel[0].delta, wheel[0].clicks, wheel[0].button),
            (-240, 0, None)
        );
        let double = followed.told(&Input {
            clicks: 2,
            delta: 120,
            ..mouse(Down, Some(Button::Left), 1, (1, 1))
        });
        assert_eq!((double[0].clicks, double[0].delta), (2, 0));
        // A press is at least one click and at most two; a move none.
        let pressed = followed.told(&Input {
            clicks: 0,
            ..mouse(Down, Some(Button::Right), 3, (1, 1))
        });
        assert_eq!(pressed[0].clicks, 1);
        let moved = followed.told(&Input {
            clicks: 2,
            ..mouse(Move, None, 3, (2, 1))
        });
        assert_eq!(moved[0].clicks, 0);
        // What is told of the buttons held beyond the three is not kept.
        followed.told(&mouse(Move, None, 0xF3, (2, 1)));
        assert_eq!(followed.buttons(), 3);
    }

    #[test]
    fn a_pen_is_reported_with_what_it_told() {
        let pen = Pen {
            pressure: 0.5,
            tilt: [10.0, -20.0],
            eraser: false,
            barrel: true,
        };
        let mut followed = Followed::default();
        let down = followed.told(&Input {
            pen: Some(pen),
            ..mouse(PointerKind::Down, Some(Button::Left), 1, (4, 4))
        });
        assert_eq!(down[0].pen, Some(pen));
    }

    #[test]
    fn a_point_of_the_window_is_found_on_the_picture_laid_in_it() {
        // 1920 × 1080 in 960 × 600: 960 × 540, 30 pixels of black above and below.
        let on = |x, y| on_picture((960, 600), (1920, 1080), (x, y));
        assert_eq!(on(0, 30), Some(((1.0, 1.0), true)));
        assert_eq!(on(959, 569), Some(((1919.0, 1079.0), true)));
        assert_eq!(on(479, 299), Some(((959.0, 539.0), true)));
        // On the bars, and beyond the window, as a captured drag goes.
        assert_eq!(on(10, 10), Some(((21.0, -39.0), false)));
        assert_eq!(on(-5, 300), Some(((-9.0, 541.0), false)));
        assert_eq!(on(960, 300), Some(((1921.0, 541.0), false)));
        // At its own size, a pixel is a pixel.
        assert_eq!(
            on_picture((64, 36), (64, 36), (3, 4)),
            Some(((3.5, 4.5), true))
        );
        // A tall picture, with bars on its sides.
        assert_eq!(
            on_picture((100, 100), (50, 100), (25, 0)),
            Some(((0.5, 0.5), true))
        );
        assert_eq!(
            on_picture((100, 100), (50, 100), (24, 0)),
            Some(((-0.5, 0.5), false))
        );
        // Nothing drawn.
        assert_eq!(on_picture((100, 100), (0, 0), (1, 1)), None);
        assert_eq!(on_picture((0, 0), (10, 10), (1, 1)), None);
    }
}
