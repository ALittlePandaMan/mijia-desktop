use mijia_peripheral_sdk::{Next, Step};

// The card uses one value per lighting effect. The two firmware families use
// different wire values for the same effect.
const EFFECTS: [(u8, u8); 22] = [
    (3, 8),   // Steady
    (4, 5),   // Breathing
    (1, 6),   // Rainbow
    (6, 1),   // Horizontal wave
    (2, 9),   // Linear gradient
    (7, 2),   // Vertical wave
    (8, 3),   // Center spread
    (9, 4),   // Stars
    (5, 7),   // Disco
    (10, 12), // Center swirl
    (11, 10), // Bottom-up
    (12, 11), // Bounce
    (13, 19), // Reactive ripple
    (14, 18), // Steady ripple
    (15, 20), // Reactive shadow
    (16, 21), // Reactive fireworks
    (17, 22), // Reactive beam
    (18, 13), // Diagonal flow
    (19, 14), // Laser rain
    (20, 15), // Sparkling dots
    (21, 16), // Fireworks
    (22, 17), // Triangular bounce
];

#[derive(Clone, Copy)]
pub(super) enum Family {
    Glw,
    Qhw,
}

impl Family {
    fn effect(self, (glw, qhw): (u8, u8)) -> u8 {
        match self {
            Self::Glw => glw,
            Self::Qhw => qhw,
        }
    }

    pub fn from_wire(self, wire: u8) -> Next<u8> {
        EFFECTS
            .iter()
            .position(|&pair| self.effect(pair) == wire)
            .map(|index| index as u8 + 1)
            .ok_or(Step::Unavailable)
    }

    pub fn to_wire(self, value: u8) -> Next<u8> {
        value
            .checked_sub(1)
            .and_then(|index| EFFECTS.get(usize::from(index)))
            .map(|&pair| self.effect(pair))
            .ok_or(Step::Unavailable)
    }
}

pub(super) fn adjustable_speed(effect: u8) -> bool {
    effect != 1 && effect != 5
}

pub(super) const STANDARD_RATES: [i32; 4] = [1000, 2000, 4000, 8000];

pub(super) fn rate_from_code(code: u8, rates: &[i32]) -> Next<i32> {
    4u8.checked_sub(code)
        .and_then(|index| rates.get(usize::from(index)).copied())
        .ok_or(Step::Unavailable)
}

pub(super) fn rate_code(hz: Option<i64>, rates: &[i32]) -> Next<u8> {
    rates
        .iter()
        .position(|&rate| hz == Some(i64::from(rate)))
        .map(|index| 4 - index as u8)
        .ok_or(Step::Unavailable)
}
