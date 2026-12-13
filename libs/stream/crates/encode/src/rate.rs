use std::time::{Duration, Instant};

use crate::{Pace, due};

pub(crate) const SETTLED: Duration = Duration::from_millis(50);
pub(crate) const SHARP: u8 = 22;
const COARSEST: u8 = 51;
const LEVELS: usize = COARSEST as usize + 1;
const HALVING: f64 = 8.0;
const BURST: Duration = Duration::from_millis(67);
const PASS: Duration = Duration::from_millis(33);
const MOTION: Duration = Duration::from_millis(50);
const MOVING_AREA: f64 = 1.0 / 8.0;
const PREVIEW_PIXELS: f64 = 160.0 * 90.0;
const LARGE_CHANGE: f64 = 0.5;
const MOTION_QUALITY: u8 = 29;
const BUSY_MOTION_QUALITY: u8 = 35;
const BUSY_SHARE: f64 = 0.75;
const START_BUDGET: f64 = 0.7;
const QUIET: Duration = Duration::from_millis(250);
const UNSEEN: f64 = 2.0;
const FIRST_MOTION: f64 = 0.5;
const SIMPLEST: f64 = 0.1;
const TRANSLATION: f64 = 0.025;
const MOST_COMPLEX: f64 = 20.0;
const LEARNS_FROM: f64 = 2048.0;
const MOST_CORRECTION: f64 = 8.0;
const SPECK: f64 = 1e-4;
const SHORTEST_WAIT: f64 = 0.001;
const LONGEST_WAIT: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Content {
    Detail,
    Motion,
    LargeMotion,
}

#[derive(Debug)]
#[must_use = "complete or cancel this reservation with Rate::coded"]
pub(crate) struct Choice {
    pub(crate) quantizer: u8,
    expected: f64,
    content: Content,
    complexity: f64,
}

pub(crate) struct Rate {
    speed: f64,
    pace: Pace,
    pictured_at: Option<Instant>,
    early_at: Option<Instant>,
    busy_at: Option<Instant>,
    // Only bytes already handed to the transport can drain. Frames
    // still in the hardware encoder reserve space until their callbacks.
    reserved: f64,
    queued: f64,
    at: Instant,
    detail: f64,
    motion: f64,
    coded: [f64; LEVELS],
    changed_at: Option<Instant>,
}

pub(crate) fn pixels(width: usize, height: usize) -> f64 {
    f64::from(u32::try_from(width.saturating_mul(height)).unwrap_or(u32::MAX))
}

fn scale(quantizer: u8) -> f64 {
    (-f64::from(quantizer) / HALVING).exp2()
}

fn speed(bitrate: u32) -> f64 {
    f64::from(bitrate.max(8_000)) / 8.0
}

impl Rate {
    pub(crate) fn new(bitrate: u32, pace: Pace, now: Instant) -> Self {
        Self {
            speed: speed(bitrate),
            pace,
            pictured_at: None,
            early_at: None,
            busy_at: None,
            reserved: 0.0,
            queued: 0.0,
            at: now,
            detail: UNSEEN,
            motion: FIRST_MOTION,
            coded: [0.0; LEVELS],
            changed_at: None,
        }
    }

    pub(crate) fn set_bitrate(&mut self, bitrate: u32, now: Instant) {
        self.drain(now);
        self.speed = speed(bitrate);
    }

    pub(crate) fn set_pace(&mut self, pace: Pace) {
        self.pace = pace;
    }

    pub(crate) fn sharp(&self) -> bool {
        self.coarsest().is_none()
    }

    pub(crate) fn picture(
        &mut self,
        changed: f64,
        whole: bool,
        pixels: f64,
        now: Instant,
    ) -> Result<Choice, Instant> {
        if !whole && let Err(later) = due(self.pace, self.pictured_at, now) {
            if self.pace == Pace::Acting || !self.motion_fits(changed, pixels, now) {
                return Err(later);
            }
            due(Pace::Acting, self.pictured_at, now)?;
            self.early_at = Some(now);
        }
        let choice = self.choose(changed, whole, pixels, now)?;
        self.pictured_at = Some(now);
        Ok(choice)
    }

    // A video can keep moving long after the last input. A preview on a
    // large desktop can be substantial even at a small share of the screen.
    fn motion_fits(&mut self, changed: f64, pixels: f64, now: Instant) -> bool {
        let moving_pixels = pixels * changed;
        if (changed < MOVING_AREA && moving_pixels < PREVIEW_PIXELS)
            || !self.changed_within(now, MOTION)
        {
            return false;
        }
        self.drain(now);
        let budget = self.carried(Pace::Acting.frame_time());
        let cost = moving_pixels * self.motion.max(SIMPLEST) * scale(SHARP);
        // Enter with spare capacity. Once motion is flowing, let single
        // frames use the full budget, but fall back as soon as it is exceeded.
        if self.queued + self.reserved > budget || cost > budget {
            self.early_at = None;
            return false;
        }
        cost <= budget * START_BUDGET
            || self
                .early_at
                .is_some_and(|at| now.saturating_duration_since(at) < QUIET)
    }

    fn busy(&self, now: Instant) -> bool {
        self.busy_at
            .is_some_and(|at| now.saturating_duration_since(at) < QUIET)
    }

    fn changed_within(&self, now: Instant, span: Duration) -> bool {
        self.changed_at
            .is_some_and(|at| now.saturating_duration_since(at) < span)
    }

    pub(crate) fn repair(
        &mut self,
        whole: bool,
        pixels: f64,
        now: Instant,
    ) -> Result<Choice, Instant> {
        // During interaction a fresh paint can carry the refresh instead of
        // sending the last picture twice. Allow a quarter frame of jitter.
        // The deadline stays fixed even if more requests arrive.
        if whole
            && self.pace == Pace::Acting
            && let Some(last) = self.pictured_at
        {
            let frame = self.pace.frame_time();
            let deadline = last + frame + frame / 4;
            if now < deadline {
                return Err(deadline);
            }
        }
        self.choose(1.0, whole, pixels, now)
    }

    fn choose(
        &mut self,
        changed: f64,
        whole: bool,
        pixels: f64,
        now: Instant,
    ) -> Result<Choice, Instant> {
        self.drain(now);
        let share = self.carried(self.pace.frame_time());
        let burst = self.carried(BURST);
        let pending = self.queued + self.reserved;
        let room = burst - pending;
        if room < share {
            return Err(self.after(share - room));
        }
        let fresh = if whole { 1.0 } else { changed.clamp(0.0, 1.0) };
        let moving = !whole && self.changed_within(now, MOTION);
        let (content, complexity, moved) = if moving {
            if self.pace == Pace::Acting && fresh >= LARGE_CHANGE {
                // Hold the tighter budget across cheap translations between
                // expensive redraws when most of a frame is still pending.
                if pending > share * BUSY_SHARE {
                    self.busy_at = Some(now);
                }
                (Content::LargeMotion, self.motion, 1.0)
            } else {
                (Content::Motion, self.motion.max(SIMPLEST), 1.0)
            }
        } else {
            // During interaction a new viewer can need a full picture.
            // Cheap touchups on the moving page underestimate its cost.
            let interactive = self.pace == Pace::Acting && self.changed_within(now, QUIET);
            let detail = if whole && !interactive {
                self.detail
            } else {
                self.detail.max(UNSEEN)
            };
            (Content::Detail, detail, 1.0 - fresh)
        };
        if fresh > 0.0 {
            self.changed_at = Some(now);
        }
        let motion_quality = if self.busy(now) {
            BUSY_MOTION_QUALITY
        } else {
            MOTION_QUALITY
        };
        let costs = |quantizer: u8| {
            (
                pixels * complexity * fresh * scale(quantizer),
                pixels * self.detail * moved * self.refining(quantizer),
            )
        };
        let target = room.min((burst - share).mul_add(fresh, share));
        // A blinking caret can prevent idle passes forever. When even one
        // step costs more than a pass, try it only on an empty queue with
        // a cheap update. Reserve the full estimate until the encoder replies.
        let spare = self.carried(PASS) - pending;
        let preview = moving && fresh < MOVING_AREA;
        let probe = preview && pending == 0.0;
        let step = if moving && (target < spare || probe) {
            self.coarsest().map(|level| level - 1)
        } else {
            None
        };
        // Hold back a quarter of the backlog from the fine-detail budget.
        // Keep at least half a frame available for fresh content.
        let fine = (share - pending / 4.0).max(share / 2.0);
        let quantizer = (SHARP..=COARSEST)
            .find(|&quantizer| {
                // A cheap animation can cut directly to video. Leave room
                // for a first picture of that area at the passive cadence.
                if preview
                    && self.pace == Pace::Watching
                    && pixels * fresh * UNSEEN * scale(quantizer) > burst
                {
                    return false;
                }
                let (new, refined) = costs(quantizer);
                let budget = if content == Content::LargeMotion && quantizer < motion_quality {
                    fine
                } else {
                    target
                };
                new + refined <= budget
                    || (step == Some(quantizer)
                        && ((new <= share && new + refined <= spare)
                            || (probe && new <= share / 4.0)))
            })
            .unwrap_or(COARSEST);
        let (new, refined) = costs(quantizer);
        self.code(quantizer, 1.0 - fresh, fresh);
        let (content, complexity) = if new >= refined {
            (content, complexity)
        } else {
            (Content::Detail, self.detail)
        };
        Ok(self.reserve(Choice {
            quantizer,
            expected: new + refined,
            content,
            complexity,
        }))
    }

    pub(crate) fn pass(&mut self, pixels: f64, now: Instant) -> Option<Result<Choice, Instant>> {
        let coarsest = self.coarsest()?;
        self.drain(now);
        let limit = self.carried(PASS);
        let room = limit - self.queued - self.reserved;
        let cost = |quantizer: u8| pixels * self.detail * self.refining(quantizer);
        let quantizer = (SHARP..coarsest)
            .find(|quantizer| cost(*quantizer) <= room)
            .unwrap_or(coarsest - 1);
        let expected = cost(quantizer);
        let step = expected.min(limit);
        if step > room {
            return Some(Err(self.after(step - room)));
        }
        if let Some(quiet) = self
            .changed_at
            .map(|at| at + QUIET)
            .filter(|quiet| expected > limit && *quiet > now)
        {
            return Some(Err(quiet));
        }
        self.code(quantizer, 1.0, 0.0);
        Some(Ok(self.reserve(Choice {
            quantizer,
            expected,
            content: Content::Detail,
            complexity: self.detail,
        })))
    }

    fn reserve(&mut self, mut choice: Choice) -> Choice {
        // Whole bytes cancel exactly even for overlapping submissions.
        choice.expected = choice.expected.round();
        self.reserved += choice.expected;
        choice
    }

    pub(crate) fn coded(&mut self, choice: Choice, bytes: usize, now: Instant) {
        self.drain(now);
        self.reserved -= choice.expected;
        let bytes = f64::from(u32::try_from(bytes).unwrap_or(u32::MAX));
        self.queued += bytes;
        // A cheap translation can be followed by a complex redraw. A small
        // prediction alone must not prevent that redraw from correcting it.
        if bytes == 0.0 || choice.expected.max(bytes) < LEARNS_FROM {
            return;
        }
        let ratio = (bytes / choice.expected).clamp(MOST_CORRECTION.recip(), MOST_CORRECTION);
        // A scroll can alternate cheap translations and expensive new text.
        // Average their byte costs linearly so the cheap frames cannot hide
        // the cost of the next redraw. Still charge the full size above.
        let correction = if choice.content == Content::LargeMotion {
            1.0 + (ratio - 1.0) / 8.0
        } else {
            ratio.sqrt()
        };
        // A translated page can mark the entire viewport dirty yet need
        // very few bytes. Let those frames reach full detail on a clear link.
        let floor = if choice.content == Content::LargeMotion && !self.busy(now) {
            TRANSLATION
        } else {
            SIMPLEST
        };
        let learned = (choice.complexity * correction).clamp(floor, MOST_COMPLEX);
        match choice.content {
            Content::Detail => self.detail = learned,
            Content::Motion | Content::LargeMotion => self.motion = learned,
        }
    }

    fn carried(&self, time: Duration) -> f64 {
        self.speed * time.as_secs_f64()
    }

    fn drain(&mut self, now: Instant) {
        let carried = self.carried(now.saturating_duration_since(self.at));
        self.queued = (self.queued - carried).max(0.0);
        self.at = self.at.max(now);
    }

    fn after(&self, excess: f64) -> Instant {
        self.at + Duration::from_secs_f64((excess / self.speed).clamp(SHORTEST_WAIT, LONGEST_WAIT))
    }

    fn coarsest(&self) -> Option<u8> {
        (SHARP + 1..=COARSEST)
            .rev()
            .find(|level| self.coded[usize::from(*level)] > SPECK)
    }

    fn refining(&self, quantizer: u8) -> f64 {
        let target = scale(quantizer);
        (quantizer + 1..=COARSEST)
            .map(|level| self.coded[usize::from(level)] * (target - scale(level)))
            .sum()
    }

    fn code(&mut self, quantizer: u8, kept: f64, fresh: f64) {
        let at = usize::from(quantizer);
        for share in &mut self.coded {
            *share *= kept;
        }
        let sharpened: f64 = self.coded[at + 1..].iter_mut().map(std::mem::take).sum();
        self.coded[at] += sharpened + fresh;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIXELS: f64 = 2560.0 * 1664.0;
    const TEXT: f64 = 0.65;
    const FRAME: Duration = Duration::from_micros(16_667);

    fn real(coded: &[f64; LEVELS], quantizer: u8, fresh: f64, complexity: f64) -> usize {
        let scale = |quantizer: u8| (-f64::from(quantizer) / 9.5).exp2();
        let refined: f64 = (quantizer + 1..=COARSEST)
            .map(|level| coded[usize::from(level)] * (scale(quantizer) - scale(level)))
            .sum();
        (PIXELS * complexity * fresh.mul_add(scale(quantizer), (1.0 - fresh) * refined)).round()
            as usize
    }

    fn queued(rate: &Rate) -> Duration {
        Duration::from_secs_f64(rate.queued / rate.speed)
    }

    fn share(rate: &Rate) -> f64 {
        rate.carried(rate.pace.frame_time())
    }

    #[test]
    fn a_new_screen_shows_within_a_burst_then_sharpens_in_passes_that_typing_need_not_wait_for() {
        for pace in [Pace::Acting, Pace::Watching] {
            for complexity in [TEXT, 4.0 * TEXT] {
                let start = Instant::now();
                let mut rate = Rate::new(10_000_000, pace, start);
                let before = rate.coded;
                let first = rate.picture(1.0, true, PIXELS, start).unwrap();
                let bytes = real(&before, first.quantizer, 1.0, complexity);
                rate.coded(first, bytes, start);
                if complexity == TEXT {
                    assert!(queued(&rate) <= BURST, "{pace:?}: {:?}", queued(&rate));
                }
                let mut now = start;
                let mut passes = 0;
                while !rate.sharp() {
                    now += FRAME;
                    let before = rate.coded;
                    match rate.pass(PIXELS, now) {
                        Some(Ok(choice)) => {
                            let bytes = real(&before, choice.quantizer, 0.0, complexity);
                            rate.coded(choice, bytes, now);
                            passes += 1;
                            let step = Duration::from_secs_f64(
                                f64::from(u32::try_from(bytes).unwrap()) / rate.speed,
                            );
                            if passes > 3 {
                                assert!(
                                    queued(&rate) <= PASS.max(step) + FRAME / 2,
                                    "{pace:?}: {:?}",
                                    queued(&rate)
                                );
                            }
                        }
                        Some(Err(at)) => assert!(at > now),
                        None => {}
                    }
                    assert!(
                        now - start < Duration::from_secs(3),
                        "{complexity} never sharp"
                    );
                }
                let typed = rate
                    .picture(0.001, false, PIXELS, now + 10 * FRAME)
                    .unwrap();
                assert_eq!(typed.quantizer, SHARP);
                assert!(typed.expected <= share(&rate));
            }
        }
    }

    #[test]
    fn a_blinking_indicator_cannot_hold_a_page_at_startup_quality() {
        let start = Instant::now();
        let mut rate = Rate::new(8_000_000, Pace::Watching, start);
        let first = rate.picture(1.0, true, PIXELS, start).unwrap();
        let bytes = real(&[0.0; LEVELS], first.quantizer, 1.0, TEXT);
        rate.coded(first, bytes, start);
        rate.set_bitrate(1_000_000, start);
        let mut now = start;
        let indicator = pixels(16, 16) / PIXELS;
        for _ in 0..6 * Pace::Watching.frame_rate() {
            now += Pace::Watching.frame_time();
            let before = rate.coded;
            if let Ok(choice) = rate.picture(indicator, false, PIXELS, now) {
                let bytes = real(&before, choice.quantizer, indicator, TEXT);
                rate.coded(choice, bytes, now);
            }
        }
        assert!(rate.sharp());
        let preview = pixels(320, 180);
        let cut = rate
            .picture(preview / PIXELS, false, PIXELS, now + 2 * FRAME)
            .unwrap();
        assert!(preview * UNSEEN * scale(cut.quantizer) <= rate.carried(BURST));
    }

    #[test]
    fn a_small_video_can_sharpen_the_surrounding_text_only_with_spare_capacity() {
        let now = Instant::now();
        let pixels = pixels(1920, 1080);
        let video = 1.0 / 9.0;
        for (queued, reserved, motion, detail, expected) in [
            (0.0, 0.0, FIRST_MOTION, 2.5, 43),
            (5_000.0, 0.0, FIRST_MOTION, 2.5, 44),
            (0.0, 5_000.0, FIRST_MOTION, 2.5, 44),
            (0.0, 0.0, 1.6, 1.0, 44),
            (0.0, 0.0, 1.33, 0.92, 43),
        ] {
            let mut rate = Rate::new(4_000_000, Pace::Acting, now);
            rate.code(44, 0.0, 1.0);
            rate.changed_at = Some(now - FRAME);
            rate.queued = queued;
            rate.reserved = reserved;
            rate.motion = motion;
            rate.detail = detail;

            let choice = rate.picture(video, false, pixels, now).unwrap();
            assert_eq!(choice.quantizer, expected);
            assert!(rate.reserved + rate.queued <= rate.carried(PASS));
            rate.coded(choice, 0, now);
            assert_eq!(rate.reserved, reserved);
        }
    }

    #[test]
    fn a_slow_hardware_frame_cannot_spend_its_transmission_time_while_encoding() {
        let start = Instant::now();
        let mut rate = Rate::new(8_000_000, Pace::Acting, start);
        let key = rate.picture(1.0, true, PIXELS, start).unwrap();
        let finished = start + 3 * BURST;
        rate.coded(key, 120_000, finished);
        let wake = rate.picture(1.0, false, PIXELS, finished).unwrap_err();
        let transmitted = Duration::from_millis(120);
        assert!(wake >= finished + transmitted - BURST + FRAME - Duration::from_micros(1));
        assert!(rate.picture(1.0, false, PIXELS, wake + FRAME).is_ok());
    }

    #[test]
    fn two_pending_pictures_keep_their_own_space_through_a_rate_change_and_a_drop() {
        let start = Instant::now();
        let mut rate = Rate::new(8_000_000, Pace::Acting, start);
        let pixels = 320.0 * 240.0;
        let first = rate.picture(1.0, true, pixels, start).unwrap();
        let next = rate.picture(1.0, false, pixels, start + FRAME).unwrap();
        let late = start + 2 * BURST;
        rate.set_bitrate(4_000_000, late);
        assert_eq!(rate.reserved, first.expected + next.expected);
        assert_eq!(rate.queued, 0.0);
        rate.coded(first, 45_000, late);
        assert_eq!(rate.reserved, next.expected);
        rate.coded(next, 0, late + Duration::from_millis(10));
        assert_eq!(rate.reserved, 0.0);
        assert_eq!(rate.queued, 40_000.0);
    }

    #[test]
    fn watching_motion_uses_spare_capacity_without_raising_the_idle_rate() {
        let start = Instant::now();
        let pixels = pixels(960, 600);
        let mut rate = Rate::new(8_000_000, Pace::Watching, start);
        let mut at = start;
        let mut sent = 0;
        for _ in 0..60 {
            at += FRAME;
            if let Ok(choice) = rate.picture(0.9, false, pixels, at) {
                rate.coded(choice, 10_000, at);
                sent += 1;
            }
        }
        assert!(sent >= 50, "sent {sent} frames");
        assert!(rate.picture(0.001, false, pixels, at + FRAME).is_err());
        rate.set_bitrate(3_000_000, at);
        assert!(rate.picture(0.9, false, pixels, at + FRAME).is_err());
        assert!(rate.picture(0.9, false, pixels, at + 2 * FRAME).is_ok());
    }

    #[test]
    fn watching_a_preview_on_a_large_canvas_keeps_up_while_capacity_allows() {
        let start = Instant::now();
        let canvas = pixels(1920, 1080);
        let preview = pixels(160, 90) / canvas;
        let indicator = pixels(16, 16) / canvas;
        let mut rate = Rate::new(5_000_000, Pace::Watching, start);
        for at in [start, start + FRAME] {
            let choice = rate.picture(preview, false, canvas, at).unwrap();
            rate.coded(choice, 800, at);
        }
        let at = start + 2 * FRAME;
        assert!(rate.picture(indicator, false, canvas, at).is_err());
        rate.set_bitrate(250_000, at);
        assert!(rate.picture(preview, false, canvas, at).is_err());
    }

    #[test]
    fn watching_motion_needs_headroom_to_restart_after_a_cut() {
        let start = Instant::now();
        let mut rate = Rate::new(8_000_000, Pace::Watching, start);
        let pixels = pixels(960, 600);
        let full = rate.carried(FRAME) / (pixels * scale(SHARP));
        let first = rate.picture(1.0, true, pixels, start).unwrap();
        rate.coded(first, 10_000, start);
        rate.motion = 0.8 * full;
        assert!(rate.picture(1.0, false, pixels, start + FRAME).is_err());
        rate.motion = 0.6 * full;
        let next = rate.picture(1.0, false, pixels, start + FRAME).unwrap();
        rate.coded(next, 10_000, start + FRAME);
        rate.motion = 0.8 * full;
        let another = rate.picture(1.0, false, pixels, start + 2 * FRAME).unwrap();
        rate.coded(another, 13_000, start + 2 * FRAME);
        let at = start + 3 * FRAME;
        rate.set_bitrate(3_000_000, at);
        assert!(rate.picture(1.0, false, pixels, at).is_err());
        rate.set_bitrate(8_000_000, at);
        assert!(rate.picture(1.0, false, pixels, at).is_err());
    }

    #[test]
    fn watching_motion_respects_pending_work_and_a_backlog() {
        let start = Instant::now();
        let pixels = pixels(960, 600);
        let mut rate = Rate::new(8_000_000, Pace::Watching, start);
        rate.motion = SIMPLEST;
        let first = rate.picture(1.0, true, pixels, start).unwrap();
        let early = start + FRAME;
        assert!(rate.picture(0.9, false, pixels, early).is_err());
        rate.coded(first, 25_000, early);
        assert!(rate.picture(0.9, false, pixels, early).is_err());
        let next = rate.picture(0.9, false, pixels, start + 2 * FRAME).unwrap();
        rate.coded(next, 8_000, start + 2 * FRAME);
        assert!(rate.picture(0.9, false, pixels, start + 3 * FRAME).is_ok());
    }

    #[test]
    fn repeated_large_changes_save_room_for_the_next_frame() {
        let now = Instant::now();
        let moving = |width, height, bitrate, changed| {
            let mut rate = Rate::new(bitrate, Pace::Acting, now);
            rate.changed_at = Some(now - FRAME);
            rate.picture(changed, false, pixels(width, height), now)
                .unwrap()
                .quantizer
        };
        // Small or cheap changes can still get full detail immediately.
        assert_eq!(moving(1280, 720, 40_000_000, 1.0), SHARP);
        assert_eq!(moving(1920, 1080, 20_000_000, 0.4), SHARP);
        // At 1080p, a single sharp frame costs almost two 60 Hz budgets.
        assert_eq!(moving(1920, 1080, 40_000_000, 1.0), MOTION_QUALITY);
        // A slow link still gets its full burst to keep text legible.
        assert_eq!(moving(1920, 1080, 8_000_000, 1.0), 32);
    }

    #[test]
    fn smoothing_detail_during_motion_still_charges_every_byte() {
        let now = Instant::now();
        let estimate = |pace, bitrate, changed| {
            let mut rate = Rate::new(bitrate, pace, now);
            rate.changed_at = Some(now - FRAME);
            let choice = rate
                .picture(changed, false, pixels(1920, 1080), now)
                .unwrap();
            let bytes = choice.expected as usize * 4;
            rate.coded(choice, bytes, now);
            assert_eq!(rate.queued, bytes as f64);
            assert_eq!(rate.reserved, 0.0);
            rate.motion
        };
        let full = estimate(Pace::Acting, 40_000_000, 1.0);
        let small = estimate(Pace::Acting, 40_000_000, 0.4);
        assert!(FIRST_MOTION < full && full < small);
        assert_eq!(estimate(Pace::Watching, 40_000_000, 1.0), small);
        assert_eq!(estimate(Pace::Acting, 8_000_000, 1.0), full);
    }

    #[test]
    fn an_expensive_redraw_after_cheap_motion_updates_the_small_viewport_estimate() {
        let mut now = Instant::now();
        let mut rate = Rate::new(6_000_000, Pace::Acting, now);
        rate.changed_at = Some(now);
        rate.motion = TRANSLATION;
        let area = pixels(960, 540);
        let mut quality = SHARP;
        for _ in 0..24 {
            now += FRAME;
            if let Ok(choice) = rate.picture(1.0, false, area, now) {
                quality = choice.quantizer;
                rate.coded(choice, 40_000, now);
            }
        }
        assert!(quality > SHARP);
    }

    #[test]
    fn a_cheap_translation_returns_to_full_detail_while_scrolling() {
        let mut now = Instant::now();
        let mut rate = Rate::new(6_000_000, Pace::Acting, now);
        rate.changed_at = Some(now);
        rate.detail = SIMPLEST;
        for _ in 0..48 {
            now += FRAME;
            let choice = rate.picture(1.0, false, pixels(1920, 1080), now).unwrap();
            rate.coded(choice, 900, now);
        }
        assert!(rate.sharp());
        // Check passive cadence against the normal cost of motion.
        rate.set_pace(Pace::Watching);
        assert!(
            rate.picture(1.0, false, pixels(1920, 1080), now + FRAME)
                .is_err()
        );
    }

    #[test]
    fn a_refresh_can_use_the_next_paint_but_cannot_wait_for_it_indefinitely() {
        let now = Instant::now();
        let area = pixels(1280, 720);
        for paints in [false, true] {
            let mut rate = Rate::new(20_000_000, Pace::Acting, now);
            let first = rate.picture(1.0, true, area, now).unwrap();
            rate.coded(first, 2_000, now);
            let deadline = rate.repair(true, area, now + FRAME / 2).unwrap_err();
            assert!(deadline >= now + FRAME && deadline < now + 2 * FRAME);
            if paints {
                assert!(rate.picture(1.0, true, area, now + FRAME).is_ok());
            } else {
                assert_eq!(rate.repair(true, area, now + FRAME).unwrap_err(), deadline);
                assert!(rate.repair(true, area, deadline).is_ok());
            }
        }
    }

    #[test]
    fn a_full_refresh_during_motion_cannot_cost_as_little_as_recent_touchups() {
        let now = Instant::now();
        let area = pixels(1920, 1080);
        let mut rate = Rate::new(16_000_000, Pace::Acting, now);
        rate.detail = SIMPLEST;
        rate.changed_at = Some(now - FRAME);
        let refresh = rate.repair(true, area, now).unwrap();
        assert!(refresh.quantizer > SHARP);
        assert!(area * UNSEEN * scale(refresh.quantizer) <= rate.carried(BURST));
        rate.coded(refresh, 0, now);
        let still = rate.repair(true, area, now + QUIET).unwrap();
        assert_eq!(still.quantizer, SHARP);
    }

    #[test]
    fn fine_scroll_detail_leaves_room_to_drain_a_backlog() {
        let now = Instant::now();
        let mut rate = Rate::new(16_000_000, Pace::Acting, now);
        rate.changed_at = Some(now - FRAME);
        rate.motion = 0.2;
        rate.queued = share(&rate);
        let moving = rate.picture(1.0, false, pixels(1920, 1080), now).unwrap();
        assert!(moving.quantizer < BUSY_MOTION_QUALITY);
        assert!(moving.expected <= share(&rate) * 0.75);
    }

    #[test]
    fn busy_scrolls_save_bandwidth_until_the_queue_stays_clear() {
        let start = Instant::now();
        let area = pixels(1920, 1080);
        let mut rate = Rate::new(8_000_000, Pace::Acting, start);
        rate.motion = 0.2;
        rate.detail = SIMPLEST;
        rate.changed_at = Some(start - FRAME);
        rate.queued = share(&rate);
        let mut now = start;
        while now < start + QUIET {
            let choice = rate.picture(1.0, false, area, now).unwrap();
            assert!(choice.quantizer > MOTION_QUALITY);
            rate.coded(choice, 8_000, now);
            now += FRAME;
        }
        let clear = rate.picture(1.0, false, area, now).unwrap();
        assert_eq!(clear.quantizer, MOTION_QUALITY);
    }

    #[test]
    fn alternating_scroll_costs_leave_room_for_each_new_picture() {
        let mut now = Instant::now();
        let mut rate = Rate::new(20_000_000, Pace::Acting, now);
        let area = pixels(1920, 1080);
        rate.changed_at = Some(now);
        // The same scroll can alternate between translated pixels and freshly
        // rasterized text. The pair fits the link at a steady quality.
        for complexity in [0.1, 0.3].into_iter().cycle().take(120) {
            now += FRAME;
            let choice = rate.picture(1.0, false, area, now).unwrap();
            let bytes = (area * complexity * scale(choice.quantizer)).round() as usize;
            rate.coded(choice, bytes, now);
        }
        assert!(queued(&rate) < 2 * FRAME);
        assert!((rate.motion - 0.2).abs() < 0.02);
    }

    #[test]
    fn motion_beyond_the_link_skips_pictures_rather_than_queue_them() {
        let start = Instant::now();
        let mut rate = Rate::new(2_000_000, Pace::Acting, start);
        let (mut sent, mut largest, mut shown) = (0, 0, 0);
        let mut now = start;
        for _ in 0..600 {
            now += FRAME;
            let before = rate.coded;
            if let Ok(choice) = rate.picture(1.0, false, PIXELS, now) {
                let bytes = real(&before, choice.quantizer, 1.0, 0.5);
                rate.coded(choice, bytes, now);
                (sent, largest, shown) = (sent + bytes, largest.max(bytes), shown + 1);
            }
        }
        let carried = rate.carried(now - start);
        let excess = f64::from(u32::try_from(sent - largest).unwrap()) - carried;
        assert!(excess <= rate.carried(BURST), "{excess}");
        assert!((10..600).contains(&shown), "{shown}");
    }
}
