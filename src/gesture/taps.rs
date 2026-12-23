use crate::events::{Corner, TapCount};

const UNIT_SQUARE_DIAGONAL: f32 = std::f32::consts::SQRT_2;

#[derive(Debug, Clone, Copy, PartialEq)]
struct ActivePress {
    corner: Corner,
    contact_id: u32,
    start_x: f32,
    start_y: f32,
    start_ms: u64,
    completed_taps: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SequenceState {
    Idle,
    Pressed(u8),
    WaitingForSecond { corner: Corner, release_ms: u64 },
    WaitingForThird { corner: Corner, release_ms: u64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct TapConfig {
    pub max_duration_ms: u64,
    pub interval_ms: u64,
    pub max_drift_ratio: f32,
    pub exact_count: bool,
}

/// Pure deterministic corner double/triple tap resolver.
/// Guarantees double-tap and triple-tap never both fire for the same sequence when `exact_count` is true.
#[derive(Debug, Clone)]
pub struct TapResolver {
    cfg: TapConfig,
    state: SequenceState,
    press: Option<ActivePress>,
}

impl TapResolver {
    pub fn new(cfg: TapConfig) -> Self {
        Self {
            cfg,
            state: SequenceState::Idle,
            press: None,
        }
    }

    pub fn update_config(&mut self, cfg: TapConfig) {
        self.cfg = cfg;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.state = SequenceState::Idle;
        self.press = None;
    }

    pub fn is_active(&self) -> bool {
        self.state != SequenceState::Idle
    }

    pub fn state_name(&self) -> &'static str {
        match self.state {
            SequenceState::Idle => "Idle",
            SequenceState::Pressed(1) => "CornerTapPress1",
            SequenceState::Pressed(2) => "CornerTapPress2",
            SequenceState::Pressed(_) => "CornerTapPress3",
            SequenceState::WaitingForSecond { .. } => "WaitingForSecondTap",
            SequenceState::WaitingForThird { .. } => "WaitingForThirdTap",
        }
    }

    /// Returns the next timestamp (ms) when a timeout should be evaluated via `tick`.
    /// Returns `None` when completely idle (enables zero-polling blocking wait).
    pub fn next_deadline_ms(&self) -> Option<u64> {
        match self.state {
            SequenceState::WaitingForSecond { release_ms, .. }
            | SequenceState::WaitingForThird { release_ms, .. } => {
                Some(release_ms.saturating_add(self.cfg.interval_ms))
            }
            SequenceState::Pressed(_) => self
                .press
                .map(|p| p.start_ms.saturating_add(self.cfg.max_duration_ms)),
            SequenceState::Idle => None,
        }
    }

    /// Process a single-finger `Down` in a corner.
    /// Returns an optional immediate action only if a previous incompatible state wasn't cleared.
    pub fn on_down(&mut self, corner: Corner, contact_id: u32, x: f32, y: f32, now_ms: u64) {
        let next_index = match self.state {
            SequenceState::WaitingForSecond {
                corner: prev,
                release_ms,
            } if prev == corner && now_ms.saturating_sub(release_ms) <= self.cfg.interval_ms => 1,
            SequenceState::WaitingForThird {
                corner: prev,
                release_ms,
            } if prev == corner && now_ms.saturating_sub(release_ms) <= self.cfg.interval_ms => 2,
            _ => 0,
        };

        self.press = Some(ActivePress {
            corner,
            contact_id,
            start_x: x,
            start_y: y,
            start_ms: now_ms,
            completed_taps: next_index,
        });
        self.state = SequenceState::Pressed(next_index + 1);
    }

    /// Process movement during a press candidate; cancels if it drifts outside the corner or past max drift.
    pub fn on_move(
        &mut self,
        contact_id: u32,
        x: f32,
        y: f32,
        current_corner: Option<Corner>,
        now_ms: u64,
    ) -> bool {
        let Some(press) = self.press else {
            return false;
        };
        if press.contact_id != contact_id {
            self.reset();
            return true;
        }
        let drift_diag = (x - press.start_x).hypot(y - press.start_y) / UNIT_SQUARE_DIAGONAL;
        let expired = now_ms.saturating_sub(press.start_ms) > self.cfg.max_duration_ms;
        if expired || current_corner != Some(press.corner) || drift_diag > self.cfg.max_drift_ratio
        {
            self.reset();
            return true;
        }
        false
    }

    /// Process `Up` for a press candidate. May immediately emit `Triple` (or `Double` when `exact_count == false`).
    pub fn on_up(
        &mut self,
        contact_id: u32,
        x: f32,
        y: f32,
        current_corner: Option<Corner>,
        now_ms: u64,
    ) -> Option<(Corner, TapCount)> {
        let press = self.press.take()?;
        if press.contact_id != contact_id {
            self.reset();
            return None;
        }
        let duration = now_ms.saturating_sub(press.start_ms);
        let drift_diag = (x - press.start_x).hypot(y - press.start_y) / UNIT_SQUARE_DIAGONAL;
        if duration > self.cfg.max_duration_ms
            || current_corner != Some(press.corner)
            || drift_diag > self.cfg.max_drift_ratio
        {
            self.reset();
            return None;
        }

        let total = press.completed_taps + 1;
        match total {
            1 => {
                self.state = SequenceState::WaitingForSecond {
                    corner: press.corner,
                    release_ms: now_ms,
                };
                None
            }
            2 => {
                if self.cfg.exact_count {
                    // Strictly hold double-tap until the third-tap window expires.
                    self.state = SequenceState::WaitingForThird {
                        corner: press.corner,
                        release_ms: now_ms,
                    };
                    None
                } else {
                    self.state = SequenceState::Idle;
                    Some((press.corner, TapCount::Double))
                }
            }
            _ => {
                self.state = SequenceState::Idle;
                Some((press.corner, TapCount::Triple))
            }
        }
    }

    /// Advance timeout state without polling loops.
    pub fn tick(&mut self, now_ms: u64) -> Option<(Corner, TapCount)> {
        match self.state {
            SequenceState::WaitingForSecond { release_ms, .. }
                if now_ms >= release_ms.saturating_add(self.cfg.interval_ms) =>
            {
                self.state = SequenceState::Idle;
                None
            }
            SequenceState::WaitingForThird { corner, release_ms }
                if now_ms >= release_ms.saturating_add(self.cfg.interval_ms) =>
            {
                self.state = SequenceState::Idle;
                Some((corner, TapCount::Double))
            }
            SequenceState::Pressed(_) => {
                if let Some(press) = self.press {
                    // Use `>=` to match `next_deadline_ms()` and prevent a 1 ms busy-spin at deadline.
                    if now_ms.saturating_sub(press.start_ms) >= self.cfg.max_duration_ms {
                        self.reset();
                    }
                }
                None
            }
            _ => None,
        }
    }
}
