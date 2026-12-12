//! `SCReAMv2` per draft 03, except that loss without a queue cuts only what parity and resends miss.

use std::{
    any::Any,
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use noq::congestion::{Controller, ControllerFactory, ControllerMetrics};
use noq_proto::RttEstimator;

const QDELAY_TARGET_LO: f64 = 0.03;
const QDELAY_TARGET_HI: f64 = 0.4;
const QDELAY_AVG_G: f64 = 1.0 / 4.0;
const QDELAY_SHORT_AVG_G: f64 = 1.0 / 5.0;
const QDELAY_LONG_AVG_G: f64 = 1.0 / 50.0;
const LATENCY_DIFF_MARGIN_1: f64 = 0.001;
const LATENCY_DIFF_MARGIN_2: f64 = 0.01;
const LATENCY_DIFF_UP_GAIN: f64 = 20.0;
const LATENCY_DIFF_DOWN_GAIN: f64 = 2.0;
const MIN_REF_WND: f64 = 3000.0;
const BYTES_IN_FLIGHT_HEAD_ROOM: f64 = 1.5;
const BETA_LOSS: f64 = 0.7;
const BETA_ECN: f64 = 0.8;
const POST_CONGESTION_DELAY_RTTS: f64 = 100.0;
const MUL_INCREASE_FACTOR: f64 = 0.02;
const VIRTUAL_RTT: f64 = 0.025;
const START_RTT_MOST: f64 = 0.2;
const REF_WND_I_UPDATE_MAX_HOLD_RTTS: f64 = 50.0;
const REF_WND_OVERHEAD_MIN: f64 = 1.5;
const REF_WND_OVERHEAD_MAX: f64 = 3.0;
const RATE_PACE_MIN: f64 = 50_000.0;
const PACKET_PACING_HEADROOM: f64 = 1.5;
const MAX_RELAXED_PACING_FACTOR: f64 = 4.0;
const RELAXED_PACING_LIMIT_LOW: f64 = 0.8;
const PACKET_OVERHEAD: f64 = 20.0;
const LOSS_RATE_GAIN: f64 = 0.0025;
const LOSS_TOLERATED: f64 = 0.02;
const ACKED_BITRATE_MARGIN: f64 = 0.8;
const BACKOFF_SCALE_LOW_TARGET_RATE: f64 = 0.25;
const TARGET_BITRATE_MAX: f64 = 100_000_000.0;
const FIRST_PACKETS: f64 = 10.0;
const QUANTUM_PACKETS: u64 = 4;
const BASE_SPAN: Duration = Duration::from_secs(10);
const BASE_SPANS: usize = 3;
const NORM_EVERY: Duration = Duration::from_millis(50);
const NORM_KEPT: usize = 200;
const NORM_AVERAGED: usize = 50;
const SMALLEST_RTT: f64 = 0.001;
const IDLE_RTT_GAIN: f64 = 1.0 / 128.0;

#[derive(Debug, Default)]
pub(crate) struct Scream;

impl ControllerFactory for Scream {
    fn build(self: Arc<Self>, now: Instant, current_mtu: u16) -> Box<dyn Controller> {
        Box::new(Window::new(now, current_mtu))
    }
}

#[derive(Debug, Default)]
pub(crate) struct Rates {
    carried: AtomicU64,
    pacing: AtomicU64,
}

impl Rates {
    #[cfg(feature = "host")]
    pub(crate) fn carried(&self) -> u64 {
        self.carried.load(Ordering::Relaxed)
    }

    #[cfg(feature = "host")]
    pub(crate) fn pacing(&self) -> u64 {
        self.pacing.load(Ordering::Relaxed)
    }
}

#[cfg(feature = "host")]
pub(crate) fn rates(controller: Box<dyn Controller>) -> Option<Arc<Rates>> {
    controller
        .into_any()
        .downcast::<Window>()
        .ok()
        .map(|window| window.rates)
}

#[derive(Debug, Clone, Copy, Default)]
struct Seen {
    loss: bool,
    ecn: bool,
}

#[derive(Debug, Clone, Copy)]
enum Reaction {
    Overflow,
    PathLoss(f64),
    Ecn,
    Queue(f64),
}

#[derive(Debug, Clone)]
struct Window {
    rates: Arc<Rates>,
    mss: f64,
    ref_wnd: f64,
    ref_wnd_i: f64,
    ref_wnd_i_update_allowed: bool,
    ref_wnd_i_update_time: Option<Instant>,
    ref_wnd_lowest: f64,
    ref_wnd_overhead: f64,
    s_rtt: f64,
    path_rtt: Option<f64>,
    idle: bool,
    base: VecDeque<(Instant, f64)>,
    qdelay: f64,
    qdelay_avg: f64,
    qdelay_avg_prev: f64,
    qdelay_avg_at: Option<Instant>,
    qdelay_target: f64,
    qdelay_short_avg: f64,
    qdelay_long_avg: f64,
    latency_diff_avg: f64,
    norms: VecDeque<f64>,
    norm_at: Option<Instant>,
    loss_rate: f64,
    loss_event_rate: f64,
    seen: Seen,
    congested: bool,
    last_congestion_detected: Option<Instant>,
    last_reaction: Option<Instant>,
    bytes_newly_acked: f64,
    bytes_in_flight: f64,
    bytes_in_flight_prev: f64,
    max_bytes_in_flight: f64,
    max_bytes_in_flight_prev: f64,
    round_at: Instant,
    acked: VecDeque<(Instant, f64)>,
    target_bitrate: f64,
}

impl Window {
    fn new(now: Instant, mtu: u16) -> Self {
        let mss = f64::from(mtu);
        let ref_wnd = (FIRST_PACKETS * mss).max(MIN_REF_WND);
        Self {
            rates: Arc::default(),
            mss,
            ref_wnd,
            ref_wnd_i: 1.0,
            ref_wnd_i_update_allowed: true,
            ref_wnd_i_update_time: None,
            ref_wnd_lowest: ref_wnd,
            ref_wnd_overhead: REF_WND_OVERHEAD_MAX,
            s_rtt: 0.1,
            path_rtt: None,
            idle: false,
            base: VecDeque::new(),
            qdelay: 0.0,
            qdelay_avg: 0.0,
            qdelay_avg_prev: 0.0,
            qdelay_avg_at: None,
            qdelay_target: QDELAY_TARGET_LO,
            qdelay_short_avg: 0.0,
            qdelay_long_avg: 0.0,
            latency_diff_avg: 0.0,
            norms: VecDeque::new(),
            norm_at: None,
            loss_rate: 0.0,
            loss_event_rate: 0.0,
            seen: Seen::default(),
            congested: false,
            last_congestion_detected: None,
            last_reaction: None,
            bytes_newly_acked: 0.0,
            bytes_in_flight: 0.0,
            bytes_in_flight_prev: 0.0,
            max_bytes_in_flight: 0.0,
            max_bytes_in_flight_prev: 0.0,
            round_at: now,
            acked: VecDeque::new(),
            target_bitrate: 0.0,
        }
    }

    fn since(earlier: Option<Instant>, now: Instant) -> f64 {
        earlier.map_or(f64::MAX, |earlier| {
            now.saturating_duration_since(earlier).as_secs_f64()
        })
    }

    fn base_rtt(&self) -> Option<f64> {
        self.base.iter().map(|(_, rtt)| *rtt).reduce(f64::min)
    }

    fn sample_base(&mut self, now: Instant, rtt: f64) {
        match self.base.back_mut() {
            Some((started, least)) if now.saturating_duration_since(*started) < BASE_SPAN => {
                *least = least.min(rtt);
            }
            _ => {
                self.base.push_back((now, rtt));
                if self.base.len() > BASE_SPANS {
                    self.base.pop_front();
                }
            }
        }
    }

    fn ref_wnd_ratio(&self) -> f64 {
        (self.mss / self.ref_wnd).min(1.0)
    }

    fn loss_rate_gain(&self) -> f64 {
        LOSS_RATE_GAIN.min(self.mss / self.ref_wnd / 2.0)
    }

    fn trim_acks(&mut self, now: Instant) -> Duration {
        let span = Duration::from_secs_f64((2.0 * self.s_rtt).max(0.04));
        while self
            .acked
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) > span)
        {
            self.acked.pop_front();
        }
        span
    }

    fn queue_backoff(&self, backoff: f64, span: Duration) -> f64 {
        // Queue reactions are at most once per round trip. Only total
        // the delivery samples when one of those reactions needs them.
        let bytes: f64 = self.acked.iter().map(|(_, bytes)| bytes).sum();
        let bitrate = 8.0 * bytes / span.as_secs_f64();
        if self.target_bitrate >= bitrate * ACKED_BITRATE_MARGIN {
            backoff
        } else if self.bytes_in_flight < self.bytes_in_flight_prev {
            0.0
        } else {
            backoff * BACKOFF_SCALE_LOW_TARGET_RATE
        }
    }

    fn update_qdelay_avg(&mut self, now: Instant) {
        if Self::since(self.qdelay_avg_at, now) < VIRTUAL_RTT.min(self.s_rtt) {
            return;
        }
        self.qdelay_avg = if self.qdelay < self.qdelay_avg {
            self.qdelay
        } else {
            QDELAY_AVG_G.mul_add(self.qdelay, (1.0 - QDELAY_AVG_G) * self.qdelay_avg)
        };
        self.update_latency_diff_avg();
        self.qdelay_avg_at = Some(now);
    }

    fn update_latency_diff_avg(&mut self) {
        self.qdelay_short_avg = self.qdelay.mul_add(
            QDELAY_SHORT_AVG_G,
            self.qdelay_short_avg * (1.0 - QDELAY_SHORT_AVG_G),
        );
        self.qdelay_long_avg = self.qdelay.mul_add(
            QDELAY_LONG_AVG_G,
            self.qdelay_long_avg * (1.0 - QDELAY_LONG_AVG_G),
        );
        if self.congested {
            let diff = (self.qdelay_short_avg - self.qdelay_long_avg - LATENCY_DIFF_MARGIN_1)
                .clamp(-LATENCY_DIFF_MARGIN_1, LATENCY_DIFF_MARGIN_1);
            if diff > 0.0 {
                let low = (self.qdelay_avg / LATENCY_DIFF_MARGIN_2).min(1.0);
                self.latency_diff_avg =
                    (LATENCY_DIFF_UP_GAIN * diff).mul_add(low, self.latency_diff_avg);
            } else {
                self.latency_diff_avg = LATENCY_DIFF_DOWN_GAIN.mul_add(diff, self.latency_diff_avg);
            }
            self.latency_diff_avg = self.latency_diff_avg.clamp(0.0, 1.0);
        } else {
            self.qdelay_long_avg = self.qdelay_short_avg;
        }
    }

    fn adjust_qdelay_target(&mut self, now: Instant) {
        if self
            .norm_at
            .is_some_and(|at| now.saturating_duration_since(at) < NORM_EVERY)
        {
            return;
        }
        self.norm_at = Some(now);
        self.norms.push_back(self.qdelay / QDELAY_TARGET_LO);
        if self.norms.len() > NORM_KEPT {
            self.norms.pop_front();
        }
        let count = f64::from(u32::try_from(self.norms.len()).unwrap_or(u32::MAX));
        let mean = self.norms.iter().sum::<f64>() / count;
        let variance = self
            .norms
            .iter()
            .map(|norm| (norm - mean).powi(2))
            .sum::<f64>()
            / count;
        let recent = self.norms.iter().rev().take(NORM_AVERAGED);
        let recent_count =
            f64::from(u32::try_from(self.norms.len().min(NORM_AVERAGED)).unwrap_or(u32::MAX));
        let average = recent.sum::<f64>() / recent_count;
        let new_target = (average + variance.sqrt()) * QDELAY_TARGET_LO;
        if self.loss_event_rate > 0.002 {
            self.qdelay_target = 1.5 * new_target;
        } else if variance < 0.2 {
            self.qdelay_target = new_target;
        } else if new_target < QDELAY_TARGET_LO {
            self.qdelay_target = (self.qdelay_target * 0.5).max(new_target);
        } else {
            self.qdelay_target *= 0.9;
        }
        self.qdelay_target = self.qdelay_target.clamp(QDELAY_TARGET_LO, QDELAY_TARGET_HI);
    }

    fn react(&mut self, now: Instant) {
        let latency_scale = 1.0 - self.latency_diff_avg;
        let mut scl = ((self.ref_wnd - self.ref_wnd_i) / self.ref_wnd_i * 8.0).powi(2);
        scl = scl.clamp(0.2, 1.0);
        if self.ref_wnd > self.ref_wnd_i && scl < 1.0 {
            scl = (scl * latency_scale).max(0.2);
        }
        let mut reaction = None;
        if Self::since(self.last_reaction, now) >= self.s_rtt {
            let loss_beyond = self.loss_rate - LOSS_TOLERATED;
            reaction = if self.seen.loss && self.qdelay_avg > self.qdelay_target / 4.0 {
                Some(Reaction::Overflow)
            } else if self.seen.loss && loss_beyond > 0.0 {
                Some(Reaction::PathLoss(loss_beyond.min(1.0 - BETA_LOSS)))
            } else if self.seen.ecn {
                Some(Reaction::Ecn)
            } else if self.qdelay_avg > self.qdelay_target / 2.0
                && self.qdelay_avg >= self.qdelay_avg_prev
            {
                Some(Reaction::Queue(
                    ((self.qdelay_avg - self.qdelay_target / 2.0) / (self.qdelay_target / 2.0))
                        .clamp(0.0, 1.0),
                ))
            } else {
                None
            };
            let lost = matches!(reaction, Some(Reaction::Overflow | Reaction::PathLoss(_)));
            self.loss_event_rate =
                0.99f64.mul_add(self.loss_event_rate, if lost { 0.01 } else { 0.0 });
            self.seen = Seen::default();
        }
        self.qdelay_avg_prev = self.qdelay_avg;
        if reaction.is_some() {
            self.congested = true;
            if !matches!(reaction, Some(Reaction::PathLoss(_))) {
                self.last_congestion_detected = Some(now);
            }
            if self.ref_wnd > (self.ref_wnd_lowest + self.mss).max(self.ref_wnd_lowest * 1.05)
                || Self::since(self.ref_wnd_i_update_time, now)
                    > REF_WND_I_UPDATE_MAX_HOLD_RTTS * self.s_rtt
            {
                self.ref_wnd_i_update_allowed = true;
            }
            if self.ref_wnd_i_update_allowed {
                self.ref_wnd_i = self.ref_wnd;
                self.ref_wnd_i_update_allowed = false;
                self.ref_wnd_i_update_time = Some(now);
            }
        }
        let span = self.trim_acks(now);
        match reaction {
            Some(Reaction::Overflow) => self.ref_wnd *= BETA_LOSS,
            Some(Reaction::PathLoss(share)) => self.ref_wnd *= 1.0 - share,
            Some(Reaction::Ecn) => self.ref_wnd *= BETA_ECN,
            Some(Reaction::Queue(alpha)) => {
                self.ref_wnd *= 1.0 - self.queue_backoff(alpha / 2.0, span)
            }
            None => {}
        }
        self.ref_wnd = self.ref_wnd.max(MIN_REF_WND);
        if reaction.is_some() {
            self.ref_wnd_lowest = self.ref_wnd;
            self.last_reaction = Some(now);
        } else {
            self.ref_wnd_lowest = self.ref_wnd_lowest.min(self.ref_wnd);
        }
        self.grow(now, scl, latency_scale);
    }

    fn grow(&mut self, now: Instant, scl: f64, latency_scale: f64) {
        let post_congestion = (Self::since(self.last_congestion_detected, now)
            / (POST_CONGESTION_DELAY_RTTS * VIRTUAL_RTT.max(self.s_rtt)))
        .clamp(0.0, 1.0)
            * latency_scale;
        let scale_factor = 1.0 + MUL_INCREASE_FACTOR * self.ref_wnd / self.mss;
        let increment_scale = (-3.0f64).mul_add(latency_scale, 4.0);
        let mut increment = self.bytes_newly_acked * self.ref_wnd_ratio() / increment_scale;
        increment *= (self.s_rtt / VIRTUAL_RTT).min(1.0);
        increment *= scl;
        let by_time = if self.last_reaction.is_none() {
            (self.s_rtt.min(START_RTT_MOST) / VIRTUAL_RTT).max(1.0)
        } else {
            1.0
        };
        let multiplier = if scale_factor > 1.0 {
            (scale_factor - 1.0).mul_add(post_congestion * by_time, 1.0)
        } else {
            scale_factor
        };
        increment *= multiplier;
        let allowed = self
            .max_bytes_in_flight
            .max(self.max_bytes_in_flight_prev)
            .mul_add(BYTES_IN_FLIGHT_HEAD_ROOM, self.mss);
        let grown = self.ref_wnd + increment;
        if grown <= allowed && self.target_bitrate < TARGET_BITRATE_MAX {
            self.ref_wnd = grown;
        }
        self.bytes_newly_acked = 0.0;
        self.ref_wnd_overhead = (REF_WND_OVERHEAD_MAX - REF_WND_OVERHEAD_MIN)
            .mul_add(latency_scale, REF_WND_OVERHEAD_MIN);
    }

    fn publish(&mut self) {
        let small_window = 1.0 - (self.ref_wnd_ratio() - 0.1).clamp(0.0, 0.2);
        let packets = self.mss / (self.mss + PACKET_OVERHEAD);
        let carried = small_window * packets * 8.0 * self.ref_wnd / self.s_rtt;
        self.target_bitrate = (carried / 1.2).min(TARGET_BITRATE_MAX);
        let (carried, pacing) = (
            carried.min(TARGET_BITRATE_MAX * 1.2) as u64,
            self.pace_bitrate() as u64,
        );
        self.rates.carried.store(carried, Ordering::Relaxed);
        self.rates.pacing.store(pacing, Ordering::Relaxed);
    }

    fn pace_bitrate(&self) -> f64 {
        let pace = self.target_bitrate.max(RATE_PACE_MIN) * PACKET_PACING_HEADROOM;
        let nominal = self.target_bitrate / TARGET_BITRATE_MAX;
        let relaxed =
            ((nominal - RELAXED_PACING_LIMIT_LOW) / (1.0 - RELAXED_PACING_LIMIT_LOW)).min(1.0);
        let scale = (1.0 - relaxed).clamp(1.0 / MAX_RELAXED_PACING_FACTOR, 1.0);
        pace / scale
    }

    fn acked_packet(&mut self, now: Instant, sent: Instant, bytes: u64, smoothed: Duration) {
        let bytes = bytes as f64;
        let round = now.saturating_duration_since(sent).as_secs_f64();
        let path_rtt = smoothed.as_secs_f64().max(SMALLEST_RTT);
        if self.path_rtt.replace(path_rtt).is_none() {
            self.s_rtt = path_rtt;
        }
        self.sample_base(now, round);
        self.qdelay = (round - self.base_rtt().unwrap_or(round)).max(0.0);
        let own_time = 8.0 * bytes / self.target_bitrate.max(RATE_PACE_MIN);
        if self.qdelay < self.qdelay_target / 4.0 + own_time {
            self.bytes_newly_acked += bytes;
        }
        if let Some((at, delivered)) = self.acked.back_mut()
            && *at == now
        {
            *delivered += bytes;
        } else {
            self.acked.push_back((now, bytes));
        }
        self.loss_rate *= 1.0 - self.loss_rate_gain();
    }

    fn follow_rtt(&mut self) {
        let Some(path) = self.path_rtt else {
            return;
        };
        let gain = if self.idle && path < self.s_rtt {
            IDLE_RTT_GAIN
        } else {
            1.0
        };
        self.s_rtt = (path - self.s_rtt).mul_add(gain, self.s_rtt);
    }

    fn turn_round(&mut self, now: Instant) {
        if now.saturating_duration_since(self.round_at).as_secs_f64() < self.s_rtt {
            return;
        }
        self.round_at = now;
        self.max_bytes_in_flight_prev = self.max_bytes_in_flight;
        self.max_bytes_in_flight = self.bytes_in_flight;
    }
}

impl Controller for Window {
    fn on_packet_sent(&mut self, _now: Instant, bytes: u16, _pn: u64) {
        self.bytes_in_flight += f64::from(bytes);
        self.max_bytes_in_flight = self.max_bytes_in_flight.max(self.bytes_in_flight);
    }

    fn on_ack(
        &mut self,
        now: Instant,
        sent: Instant,
        bytes: u64,
        _pn: u64,
        _app_limited: bool,
        rtt: &RttEstimator,
    ) {
        self.acked_packet(now, sent, bytes, rtt.get());
    }

    fn on_end_acks(
        &mut self,
        now: Instant,
        in_flight: u64,
        app_limited: bool,
        _largest_packet_num_acked: Option<u64>,
    ) {
        self.idle = app_limited;
        self.follow_rtt();
        self.bytes_in_flight_prev = self.bytes_in_flight;
        let in_flight = in_flight as f64;
        self.bytes_in_flight = in_flight;
        self.update_qdelay_avg(now);
        self.adjust_qdelay_target(now);
        self.react(now);
        self.publish();
        self.turn_round(now);
    }

    fn on_congestion_event(
        &mut self,
        _now: Instant,
        _sent: Instant,
        is_persistent_congestion: bool,
        is_ecn: bool,
        _lost_bytes: u64,
        _largest_lost_pn: u64,
    ) {
        if is_ecn {
            self.seen.ecn = true;
        } else {
            self.seen.loss = true;
        }
        if is_persistent_congestion {
            self.ref_wnd = MIN_REF_WND;
            self.publish();
        }
    }

    fn on_packet_lost(&mut self, lost_bytes: u16, _pn: u64, _now: Instant) {
        let gain = self.loss_rate_gain();
        self.loss_rate = (1.0 - gain).mul_add(self.loss_rate, gain);
        self.bytes_in_flight = (self.bytes_in_flight - f64::from(lost_bytes)).max(0.0);
    }

    fn on_mtu_update(&mut self, new_mtu: u16) {
        self.mss = f64::from(new_mtu);
    }

    fn window(&self) -> u64 {
        (self.ref_wnd * self.ref_wnd_overhead).max(2.0 * self.mss) as u64
    }

    fn metrics(&self) -> ControllerMetrics {
        let (pacing, bandwidth, mss) = (
            (self.pace_bitrate() / 8.0) as u64,
            self.target_bitrate as u64,
            self.mss as u64,
        );
        let mut metrics = ControllerMetrics::default();
        metrics.congestion_window = self.window();
        metrics.pacing_rate = Some(pacing);
        metrics.bandwidth_estimate = Some(bandwidth);
        metrics.send_quantum = Some(QUANTUM_PACKETS * mss);
        metrics
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        ((FIRST_PACKETS * self.mss).max(MIN_REF_WND) * REF_WND_OVERHEAD_MAX) as u64
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_acknowledged_together_expire_together() {
        let start = Instant::now();
        let rtt = Duration::from_millis(50);
        let mut window = Window::new(start, 1200);
        let at = start + rtt;
        window.acked_packet(at, start, 1200, rtt);
        window.acked_packet(at, start, 800, rtt);
        window.on_end_acks(at, 0, false, Some(2));
        assert_eq!(window.acked.len(), 1);
        assert_eq!(window.acked.front(), Some(&(at, 2000.0)));

        let next = at + rtt;
        window.acked_packet(next, at, 1000, rtt);
        window.on_end_acks(next, 0, false, Some(3));
        let edge = at + rtt * 2;
        window.on_end_acks(edge, 0, false, None);
        assert_eq!(window.acked.len(), 2);
        window.on_end_acks(edge + Duration::from_micros(1), 0, false, None);
        assert_eq!(window.acked.front(), Some(&(next, 1000.0)));
        window.on_end_acks(next + rtt * 3, 0, false, None);
        assert!(window.acked.is_empty());
    }

    #[test]
    fn a_queue_cut_accounts_for_delivery_and_a_draining_window() {
        let start = Instant::now();
        let rtt = Duration::from_millis(10);
        let mut window = Window::new(start, 1200);
        window.acked_packet(start + rtt, start, 1000, rtt);
        let span = window.trim_acks(start + rtt);
        assert_eq!(span, Duration::from_millis(40));
        window.target_bitrate = 160_000.0;
        let backoff = 0.5;
        assert!((window.queue_backoff(backoff, span) - backoff).abs() < f64::EPSILON);
        window.target_bitrate -= 1.0;
        let softened = backoff * BACKOFF_SCALE_LOW_TARGET_RATE;
        assert!((window.queue_backoff(backoff, span) - softened).abs() < f64::EPSILON);
        window.bytes_in_flight_prev = 1200.0;
        assert!(window.queue_backoff(backoff, span).abs() < f64::EPSILON);
    }
}
