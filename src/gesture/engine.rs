use crate::config::{Axis, BrightnessBackendKind, Edge, EdgeAction, EdgeTapConfig};
use crate::events::{
    ContactPhase, ContactSample, CoordinateSpace, EdgeStepKind, GestureCommand, InputEvent,
    InputSource, SystemSnapshot,
};
use crate::gesture::shapes::ShapeStroke;
use crate::gesture::taps::{TapConfig, TapResolver};
use crate::gesture::zones::{Zone, ZoneMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlideKind {
    Volume,
    Brightness,
    Step(EdgeStepKind),
}

#[derive(Debug, Clone, PartialEq)]
struct SlideState {
    kind: SlideKind,
    source: InputSource,
    contact_id: u32,
    edge: Edge,
    axis: Axis,
    positive_direction_increases: bool,
    percent_per_pad_ratio: f32,
    step_ratio: f32,
    min_percent: f32,
    max_percent: f32,
    update_interval_ms: u64,
    start_x: f32,
    start_y: f32,
    baseline_percent: f32,
    activated: bool,
    last_write_ms: Option<u64>,
    last_emitted_rounded: Option<i32>,
    last_emitted_step: i32,
}

#[derive(Debug, Clone)]
enum EngineState {
    Idle,
    TrackingSlide(SlideState),
    /// Non-zone or disallowed single-finger contact; latched until lift so sliding INTO an edge
    /// strip from the center never triggers a gesture.
    IgnoredContact,
}

/// Pure deterministic gesture state machine.
/// Contains ZERO Win32, COM, WMI, file I/O, sleep, or process-launch calls.
#[derive(Debug, Clone)]
pub struct GestureEngine {
    cfg: EdgeTapConfig,
    zones: ZoneMap,
    taps: TapResolver,
    shape: ShapeStroke,
    state: EngineState,
    allow_screen_edge: bool,
}

impl GestureEngine {
    pub fn new(cfg: EdgeTapConfig, allow_screen_edge: bool) -> Self {
        let zones = ZoneMap::from(&cfg.zones);
        let taps = TapResolver::new(tap_config_from(&cfg));
        Self {
            cfg,
            zones,
            taps,
            shape: ShapeStroke::default(),
            state: EngineState::Idle,
            allow_screen_edge,
        }
    }

    pub fn update_config(&mut self, cfg: EdgeTapConfig, allow_screen_edge: bool) {
        self.zones = ZoneMap::from(&cfg.zones);
        self.taps.update_config(tap_config_from(&cfg));
        self.shape.clear();
        self.cfg = cfg;
        self.allow_screen_edge = allow_screen_edge;
        self.state = EngineState::Idle;
    }

    pub fn set_allow_screen_edge(&mut self, allow: bool) {
        self.allow_screen_edge = allow;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.state = EngineState::Idle;
        self.taps.reset();
        self.shape.clear();
    }

    pub fn state_name(&self) -> &'static str {
        match &self.state {
            EngineState::TrackingSlide(s) => match s.kind {
                SlideKind::Volume if s.activated => "TrackingVolume",
                SlideKind::Volume => "VolumeCandidate",
                SlideKind::Brightness if s.activated => "TrackingBrightness",
                SlideKind::Brightness => "BrightnessCandidate",
                SlideKind::Step(_) if s.activated => "TrackingEdgeStep",
                SlideKind::Step(_) => "EdgeStepCandidate",
            },
            EngineState::IgnoredContact if self.shape.is_active() => "TrackingShape",
            EngineState::IgnoredContact => "IgnoredContact",
            EngineState::Idle => self.taps.state_name(),
        }
    }

    /// Next deadline (ms) for multi-tap resolution timeout; `None` when idle.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.taps.next_deadline_ms()
    }

    /// Advance internal timers using caller-supplied monotonic timestamp.
    pub fn on_tick(&mut self, now_ms: u64) -> Vec<GestureCommand> {
        let mut out = Vec::new();
        if let Some((corner, tap_count)) = self.taps.tick(now_ms) {
            out.push(GestureCommand::CornerTap {
                corner,
                tap_count,
                timestamp_ms: now_ms,
            });
            out.push(GestureCommand::StateChanged {
                state: self.state_name(),
                timestamp_ms: now_ms,
            });
        }
        out
    }

    /// Consume one normalized input event and return zero or more pure commands.
    pub fn on_event(&mut self, event: InputEvent, snapshot: SystemSnapshot) -> Vec<GestureCommand> {
        let mut out = Vec::new();
        match event {
            InputEvent::Reset(_) => {
                self.reset();
            }
            InputEvent::FrameSync {
                contact_count,
                timestamp_ms,
                ..
            } => {
                if self.cfg.recognition.cancel_on_contact_count_change && contact_count > 1 {
                    let was_active =
                        !matches!(self.state, EngineState::Idle) || self.taps.is_active();
                    self.reset();
                    if was_active {
                        out.push(GestureCommand::StateChanged {
                            state: "CancelledMultiContact",
                            timestamp_ms,
                        });
                    }
                }
            }
            InputEvent::Contact(sample) => {
                self.handle_contact(&sample, snapshot, &mut out);
            }
            InputEvent::ScreenPointer {
                x,
                y,
                screen_width,
                screen_height,
                button_down,
                timestamp_ms,
            } => {
                if self.allow_screen_edge {
                    self.handle_screen_pointer(
                        x,
                        y,
                        screen_width,
                        screen_height,
                        button_down,
                        timestamp_ms,
                        snapshot,
                        &mut out,
                    );
                }
            }
        }
        out
    }

    fn handle_contact(
        &mut self,
        sample: &ContactSample,
        snapshot: SystemSnapshot,
        out: &mut Vec<GestureCommand>,
    ) {
        if sample.coordinate_space == CoordinateSpace::ScreenPixels {
            // Never process screen pixels through the physical-touchpad state machine.
            return;
        }
        if sample.phase == ContactPhase::Cancel {
            self.reset();
            out.push(GestureCommand::StateChanged {
                state: "Idle",
                timestamp_ms: sample.timestamp_ms,
            });
            return;
        }

        let Some((nx, ny)) = sample.as_touchpad_normalized() else {
            // Invalid/non-finite/out-of-range coordinates cancel active state safely.
            self.reset();
            return;
        };

        // First flush any expired tap timeout before interpreting a fresh contact event.
        if let Some((corner, tap_count)) = self.taps.tick(sample.timestamp_ms) {
            out.push(GestureCommand::CornerTap {
                corner,
                tap_count,
                timestamp_ms: sample.timestamp_ms,
            });
        }

        // Reject unexpected contact counts for single-finger v1 gestures.
        if self.cfg.recognition.cancel_on_contact_count_change && sample.contact_count > 1 {
            let was_active = !matches!(self.state, EngineState::Idle) || self.taps.is_active();
            self.reset();
            if was_active {
                out.push(GestureCommand::StateChanged {
                    state: "CancelledMultiContact",
                    timestamp_ms: sample.timestamp_ms,
                });
            }
            return;
        }

        // Palm rejection: cancel if firmware marks contact low-confidence.
        if self.cfg.recognition.require_confident_contacts && !sample.confidence {
            self.reset();
            return;
        }

        // Physical clickpad click should pass through cleanly as click/drag, not edge gesture.
        if sample.button_pressed {
            self.reset();
            return;
        }

        match sample.phase {
            ContactPhase::Down => {
                // Only initiate from Idle (ignoring stale IgnoredContact if a new single contact arrived).
                if !matches!(self.state, EngineState::Idle) {
                    self.state = EngineState::Idle;
                }
                let zone = self.zones.classify(nx, ny);
                match zone {
                    Zone::Corner(corner) => {
                        self.taps
                            .on_down(corner, sample.contact_id, nx, ny, sample.timestamp_ms);
                        out.push(GestureCommand::StateChanged {
                            state: self.state_name(),
                            timestamp_ms: sample.timestamp_ms,
                        });
                    }
                    Zone::Edge(edge) => {
                        // Starting an edge slide invalidates any pending corner tap sequence.
                        self.taps.reset();
                        if let Some(slide) = self.try_start_slide(
                            edge,
                            sample.source,
                            sample.contact_id,
                            nx,
                            ny,
                            snapshot,
                        ) {
                            self.state = EngineState::TrackingSlide(slide);
                            out.push(GestureCommand::StateChanged {
                                state: self.state_name(),
                                timestamp_ms: sample.timestamp_ms,
                            });
                        } else {
                            self.state = EngineState::IgnoredContact;
                        }
                    }
                    Zone::Center => {
                        self.taps.reset();
                        if self.cfg.shapes.enabled {
                            self.shape
                                .begin(sample.contact_id, nx, ny, sample.timestamp_ms);
                        } else {
                            self.shape.clear();
                        }
                        self.state = EngineState::IgnoredContact;
                    }
                }
            }
            ContactPhase::Move => {
                if self.taps.is_active() {
                    let cur_corner = match self.zones.classify(nx, ny) {
                        Zone::Corner(c) => Some(c),
                        _ => None,
                    };
                    if self
                        .taps
                        .on_move(sample.contact_id, nx, ny, cur_corner, sample.timestamp_ms)
                    {
                        out.push(GestureCommand::StateChanged {
                            state: "Idle",
                            timestamp_ms: sample.timestamp_ms,
                        });
                    }
                    return;
                }
                if self.shape.is_active() {
                    if self.shape.contact_id() != sample.contact_id {
                        self.reset();
                        return;
                    }
                    self.shape.push(nx, ny);
                    return;
                }
                if let EngineState::TrackingSlide(slide) = &mut self.state {
                    if slide.contact_id != sample.contact_id {
                        self.reset();
                        return;
                    }
                    if let Some(cmd) = step_slide(
                        slide,
                        nx,
                        ny,
                        self.cfg.recognition.drag_deadzone_ratio,
                        sample.timestamp_ms,
                    ) {
                        out.push(cmd);
                    }
                }
            }
            ContactPhase::Up => {
                if self.taps.is_active() {
                    let cur_corner = match self.zones.classify(nx, ny) {
                        Zone::Corner(c) => Some(c),
                        _ => None,
                    };
                    if let Some((corner, tap_count)) =
                        self.taps
                            .on_up(sample.contact_id, nx, ny, cur_corner, sample.timestamp_ms)
                    {
                        out.push(GestureCommand::CornerTap {
                            corner,
                            tap_count,
                            timestamp_ms: sample.timestamp_ms,
                        });
                    }
                    out.push(GestureCommand::StateChanged {
                        state: self.state_name(),
                        timestamp_ms: sample.timestamp_ms,
                    });
                    return;
                }
                if self.shape.is_active() {
                    if self.shape.contact_id() == sample.contact_id
                        && let Some((shape, score)) = self.shape.finish(
                            nx,
                            ny,
                            sample.timestamp_ms,
                            self.cfg.shapes.min_size_ratio,
                            self.cfg.shapes.min_confidence,
                        )
                    {
                        out.push(GestureCommand::ShapeDrawn {
                            shape,
                            score,
                            timestamp_ms: sample.timestamp_ms,
                        });
                    } else {
                        self.shape.clear();
                    }
                    self.state = EngineState::Idle;
                    out.push(GestureCommand::StateChanged {
                        state: "Idle",
                        timestamp_ms: sample.timestamp_ms,
                    });
                    return;
                }
                if let EngineState::TrackingSlide(slide) = &mut self.state {
                    if slide.contact_id == sample.contact_id {
                        // Emit final clamped target on lift if it moved meaningfully past last emitted value.
                        if let Some(cmd) = step_slide_final(
                            slide,
                            nx,
                            ny,
                            self.cfg.recognition.drag_deadzone_ratio,
                            sample.timestamp_ms,
                        ) {
                            out.push(cmd);
                        }
                    }
                }
                self.state = EngineState::Idle;
                out.push(GestureCommand::StateChanged {
                    state: "Idle",
                    timestamp_ms: sample.timestamp_ms,
                });
            }
            ContactPhase::Cancel => unreachable!(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_screen_pointer(
        &mut self,
        x: f32,
        y: f32,
        screen_width: f32,
        screen_height: f32,
        button_down: bool,
        timestamp_ms: u64,
        snapshot: SystemSnapshot,
        out: &mut Vec<GestureCommand>,
    ) {
        if !x.is_finite()
            || !y.is_finite()
            || !screen_width.is_finite()
            || !screen_height.is_finite()
            || screen_width <= 0.0
            || screen_height <= 0.0
        {
            self.reset();
            return;
        }
        let nx = (x / screen_width).clamp(0.0, 1.0);
        let ny = (y / screen_height).clamp(0.0, 1.0);

        if !button_down {
            if matches!(self.state, EngineState::TrackingSlide(_)) {
                self.state = EngineState::Idle;
                out.push(GestureCommand::StateChanged {
                    state: "Idle",
                    timestamp_ms,
                });
            }
            return;
        }

        match &mut self.state {
            EngineState::Idle => {
                // Screen-edge fallback requires holding left button while dragging along the monitor edge.
                let zone = self
                    .zones
                    .classify_screen_edge(x, y, screen_width, screen_height);
                if let Zone::Edge(edge) = zone {
                    if let Some(slide) = self.try_start_slide(
                        edge,
                        InputSource::MouseHookScreenEdge,
                        0,
                        nx,
                        ny,
                        snapshot,
                    ) {
                        self.state = EngineState::TrackingSlide(slide);
                    } else {
                        self.state = EngineState::IgnoredContact;
                    }
                } else {
                    self.state = EngineState::IgnoredContact;
                }
            }
            EngineState::TrackingSlide(slide) => {
                if let Some(cmd) = step_slide(
                    slide,
                    nx,
                    ny,
                    self.cfg.recognition.drag_deadzone_ratio,
                    timestamp_ms,
                ) {
                    out.push(cmd);
                }
            }
            EngineState::IgnoredContact => {}
        }
    }

    fn try_start_slide(
        &self,
        edge: Edge,
        source: InputSource,
        contact_id: u32,
        nx: f32,
        ny: f32,
        snapshot: SystemSnapshot,
    ) -> Option<SlideState> {
        let extra = match edge {
            Edge::Left => Some((
                self.cfg.extra_edges.left_action,
                Axis::Vertical,
                !self.cfg.extra_edges.left_invert,
            )),
            Edge::Top => Some((
                self.cfg.extra_edges.top_action,
                Axis::Horizontal,
                !self.cfg.extra_edges.top_invert,
            )),
            Edge::Bottom => Some((
                self.cfg.extra_edges.bottom_action,
                Axis::Horizontal,
                !self.cfg.extra_edges.bottom_invert,
            )),
            _ => None,
        };

        let make_percent_slide = |kind: SlideKind,
                                  axis: Axis,
                                  pos_inc: bool,
                                  rate: f32,
                                  min_p: u8,
                                  max_p: u8,
                                  hz: u32,
                                  baseline: f32| {
            SlideState {
                kind,
                source,
                contact_id,
                edge,
                axis,
                positive_direction_increases: pos_inc,
                percent_per_pad_ratio: rate,
                step_ratio: self.cfg.extra_edges.step_ratio.clamp(0.02, 0.25),
                min_percent: f32::from(min_p),
                max_percent: f32::from(max_p),
                update_interval_ms: (1000 / u64::from(hz.max(1))).max(1),
                start_x: nx,
                start_y: ny,
                baseline_percent: baseline.clamp(f32::from(min_p), f32::from(max_p)),
                activated: false,
                last_write_ms: None,
                last_emitted_rounded: None,
                last_emitted_step: 0,
            }
        };

        if let Some((action, axis, pos_inc)) = extra {
            match action {
                EdgeAction::Volume if self.cfg.volume.enabled => {
                    let b = snapshot.volume_percent?;
                    if b.is_finite() {
                        return Some(make_percent_slide(
                            SlideKind::Volume,
                            axis,
                            pos_inc,
                            self.cfg.volume.percent_per_pad_ratio,
                            self.cfg.volume.minimum_percent,
                            self.cfg.volume.maximum_percent,
                            self.cfg.volume.update_hz,
                            b,
                        ));
                    }
                }
                EdgeAction::Brightness
                    if self.cfg.brightness.enabled
                        && self.cfg.brightness.backend != BrightnessBackendKind::Disabled =>
                {
                    let b = snapshot.brightness_percent?;
                    if b.is_finite() {
                        return Some(make_percent_slide(
                            SlideKind::Brightness,
                            axis,
                            pos_inc,
                            self.cfg.brightness.percent_per_pad_ratio,
                            self.cfg.brightness.minimum_percent,
                            self.cfg.brightness.maximum_percent,
                            self.cfg.brightness.update_hz,
                            b,
                        ));
                    }
                }
                EdgeAction::ScrollVertical
                | EdgeAction::ScrollHorizontal
                | EdgeAction::TabSwitch
                | EdgeAction::MediaSeek => {
                    let step_kind = match action {
                        EdgeAction::ScrollVertical => EdgeStepKind::ScrollVertical,
                        EdgeAction::ScrollHorizontal => EdgeStepKind::ScrollHorizontal,
                        EdgeAction::TabSwitch => EdgeStepKind::TabSwitch,
                        EdgeAction::MediaSeek => EdgeStepKind::MediaSeek,
                        _ => unreachable!(),
                    };
                    return Some(SlideState {
                        kind: SlideKind::Step(step_kind),
                        source,
                        contact_id,
                        edge,
                        axis,
                        positive_direction_increases: pos_inc,
                        percent_per_pad_ratio: 100.0,
                        step_ratio: self.cfg.extra_edges.step_ratio.clamp(0.02, 0.25),
                        min_percent: 0.0,
                        max_percent: 100.0,
                        update_interval_ms: 40,
                        start_x: nx,
                        start_y: ny,
                        baseline_percent: 0.0,
                        activated: false,
                        last_write_ms: None,
                        last_emitted_rounded: None,
                        last_emitted_step: 0,
                    });
                }
                _ => {}
            }
        }

        if self.cfg.volume.enabled && self.cfg.volume.edge == edge {
            let baseline = snapshot.volume_percent?;
            if !baseline.is_finite() {
                return None;
            }
            return Some(make_percent_slide(
                SlideKind::Volume,
                self.cfg.volume.axis,
                self.cfg.volume.up_increases,
                self.cfg.volume.percent_per_pad_ratio,
                self.cfg.volume.minimum_percent,
                self.cfg.volume.maximum_percent,
                self.cfg.volume.update_hz,
                baseline,
            ));
        }

        if self.cfg.brightness.enabled
            && self.cfg.brightness.backend != BrightnessBackendKind::Disabled
            && self.cfg.brightness.edge == edge
        {
            let baseline = snapshot.brightness_percent?;
            if !baseline.is_finite() {
                return None;
            }
            return Some(make_percent_slide(
                SlideKind::Brightness,
                self.cfg.brightness.axis,
                self.cfg.brightness.right_increases,
                self.cfg.brightness.percent_per_pad_ratio,
                self.cfg.brightness.minimum_percent,
                self.cfg.brightness.maximum_percent,
                self.cfg.brightness.update_hz,
                baseline,
            ));
        }

        None
    }
}

fn step_slide(
    slide: &mut SlideState,
    nx: f32,
    ny: f32,
    deadzone_ratio: f32,
    now_ms: u64,
) -> Option<GestureCommand> {
    let raw_delta = match slide.axis {
        // On touchpad surface, y=0 is top, y=1 is bottom, so moving UP yields positive delta.
        Axis::Vertical => slide.start_y - ny,
        // Moving RIGHT yields positive delta.
        Axis::Horizontal => nx - slide.start_x,
    };
    let signed_delta = if slide.positive_direction_increases {
        raw_delta
    } else {
        -raw_delta
    };

    if !slide.activated {
        if signed_delta.abs() <= deadzone_ratio {
            return None;
        }
        slide.activated = true;
    }

    let effective = if signed_delta > deadzone_ratio {
        signed_delta - deadzone_ratio
    } else if signed_delta < -deadzone_ratio {
        signed_delta + deadzone_ratio
    } else {
        0.0
    };

    if let SlideKind::Step(step_kind) = slide.kind {
        let step_ratio = slide.step_ratio.max(0.02);
        let step_idx = (effective / step_ratio).trunc() as i32;
        let delta = step_idx - slide.last_emitted_step;
        if delta == 0 {
            return None;
        }
        slide.last_emitted_step = step_idx;
        slide.last_write_ms = Some(now_ms);
        return Some(GestureCommand::StepEdge {
            kind: step_kind,
            steps: delta,
            source: slide.source,
            timestamp_ms: now_ms,
        });
    }

    let target = (slide.baseline_percent + effective * slide.percent_per_pad_ratio)
        .clamp(slide.min_percent, slide.max_percent);
    let rounded = target.round() as i32;

    // Suppress no-op writes matching either the last emitted value or the untouched baseline.
    if slide.last_emitted_rounded == Some(rounded)
        || (slide.last_emitted_rounded.is_none()
            && rounded == slide.baseline_percent.round() as i32)
    {
        return None;
    }
    if let Some(last_ms) = slide.last_write_ms {
        if now_ms.saturating_sub(last_ms) < slide.update_interval_ms {
            return None;
        }
    }

    slide.last_write_ms = Some(now_ms);
    slide.last_emitted_rounded = Some(rounded);

    Some(match slide.kind {
        SlideKind::Volume => GestureCommand::SetVolumePercent {
            percent: rounded as f32,
            source: slide.source,
            timestamp_ms: now_ms,
        },
        SlideKind::Brightness => GestureCommand::SetBrightnessPercent {
            percent: rounded as f32,
            source: slide.source,
            timestamp_ms: now_ms,
        },
        SlideKind::Step(_) => unreachable!(),
    })
}

fn step_slide_final(
    slide: &mut SlideState,
    nx: f32,
    ny: f32,
    deadzone_ratio: f32,
    now_ms: u64,
) -> Option<GestureCommand> {
    if !slide.activated {
        return None;
    }
    // Temporarily allow immediate emit on lift only if target actually changed by >= 1%.
    let saved_last_write = slide.last_write_ms.take();
    let res = step_slide(slide, nx, ny, deadzone_ratio, now_ms);
    if res.is_none() {
        slide.last_write_ms = saved_last_write;
    }
    res
}

fn tap_config_from(cfg: &EdgeTapConfig) -> TapConfig {
    TapConfig {
        max_duration_ms: cfg.recognition.tap_max_duration_ms,
        interval_ms: cfg.recognition.tap_interval_ms,
        max_drift_ratio: cfg.recognition.tap_max_drift_ratio,
        exact_count: cfg.recognition.corner_action_exact_count,
    }
}
