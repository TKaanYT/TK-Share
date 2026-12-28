//! Timing for picture and sound: Wi-Fi delivers in bursts, eyes and ears want an even flow.
use std::collections::VecDeque;
use std::time::Duration;

/// Shows every picture the same short time after the phone made it. That time is only as long as the
/// Wi-Fi's present unevenness needs, and never long enough to be felt under the mouse.
#[derive(Default)]
pub struct Pace { base: Option<f64>, spread: f64 }

impl Pace {
    const MOST: f64 = 45.0;

    /// `made`: the phone's clock, `came` and `now`: ours, all in milliseconds. How long to hold the picture back.
    pub fn hold(&mut self, made: f64, came: f64, now: f64) -> Duration {
        let travel = came - made; // plus the unknown difference of the clocks
        // Creeps upwards, so a drifting clock or a lasting change of the network is followed.
        let mut base = self.base.map_or(travel, |b| (b + 0.02).min(travel));
        if travel - base > 3000.0 { base = travel }
        self.base = Some(base);
        let late = travel - base;
        // A real hiccup is too long to hide; growing for it would only add delay.
        if late <= self.spread { self.spread *= 0.999 } else if late < 2.0 * Self::MOST { self.spread += (late.min(Self::MOST) - self.spread) * 0.3 }
        Duration::from_secs_f64((made + base + self.spread - now).clamp(0.0, Self::MOST) / 1000.0)
    }
}

pub const RATE: f32 = 48_000.0;
const LEAST: f32 = 0.06 * RATE;
const MOST: f32 = 0.35 * RATE;
/// More than this above the wanted reserve is old sound: jump instead of staying behind.
const EXCESS: f32 = 0.1 * RATE;
/// How much more is kept after each gap.
const STEP: f32 = 0.04 * RATE;

/// Reserve of sound between network and speaker. Grows after a gap and shrinks again while all is well.
pub struct Reserve { queue: VecDeque<[f32; 2]>, want: f32, at: f32, gain: f32, playing: bool, ended: bool, last: [f32; 2], pub gaps: u32 }

impl Default for Reserve {
    fn default() -> Self { Self { queue: VecDeque::new(), want: LEAST, at: 0.0, gain: 0.0, playing: false, ended: false, last: [0.0; 2], gaps: 0 } }
}

impl Reserve {
    pub fn push(&mut self, sound: impl IntoIterator<Item = [f32; 2]>) {
        self.ended = false;
        self.queue.extend(sound);
        if self.queue.len() as f32 > self.want + EXCESS { self.queue.drain(..self.queue.len() - self.want as usize); }
    }
    /// The phone fell silent: running out now is not a gap.
    pub fn end(&mut self) { self.ended = true }
    pub fn seconds(&self) -> f32 { self.queue.len() as f32 / RATE }

    pub fn pull(&mut self, out: &mut [[f32; 2]]) {
        self.want = (self.want - out.len() as f32 * 0.005).max(LEAST);
        if !self.playing { self.playing = self.queue.len() as f32 >= if self.ended { 2.0 } else { self.want } }
        // The two devices' clocks differ a little; an inaudible change of speed keeps the reserve level.
        let speed = 1.0 + ((self.queue.len() as f32 - self.want) / self.want * 0.006).clamp(-0.006, 0.006);
        for o in out {
            if self.playing && self.queue.len() < 2 {
                self.playing = false;
                self.queue.clear();
                if !self.ended { self.gaps += 1; self.want = (self.want + STEP).min(MOST) }
            }
            if self.playing {
                let (a, b) = (self.queue[0], self.queue[1]);
                self.last = [a[0] + (b[0] - a[0]) * self.at, a[1] + (b[1] - a[1]) * self.at];
                self.at += speed;
                while self.at >= 1.0 { self.at -= 1.0; self.queue.pop_front(); }
                self.gain = (self.gain + 1.0 / 240.0).min(1.0);
            } else {
                self.gain = (self.gain - 1.0 / 240.0).max(0.0); // fades instead of clicking
            }
            *o = self.last.map(|s| s * self.gain);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uneven_pictures_are_shown_evenly() {
        // 60 pictures a second, each 0 to 30 ms late, now and then one stuck for 300 ms.
        let (mut p, mut shown) = (Pace::default(), Vec::new());
        let mut free: f64 = 0.0;
        for i in 0..1200u32 {
            let made = i as f64 * 16.667;
            let late = if i % 200 == 199 { 300.0 } else { (i * 7919 % 31) as f64 };
            let came = (made + 5000.0 + late).max(free);
            free = came;
            let at = came + p.hold(made, came, came).as_secs_f64() * 1000.0;
            // Pictures caught behind a stuck one cannot be on time.
            if i > 200 && came - made - 5000.0 <= 30.0 { shown.push(at - made - 5000.0) }
        }
        let (low, high) = shown.iter().fold((f64::MAX, 0.0f64), |(l, h), d| (l.min(*d), h.max(*d)));
        assert!(shown.len() > 850 && high <= 46.0, "delay {low}..{high}, {} pictures", shown.len());
        assert!(high - low < 16.7, "arrives 0..30 late, shown {low}..{high}");
    }

    #[test]
    fn a_phone_clock_that_jumps_does_not_stop_the_picture() {
        let mut p = Pace::default();
        p.hold(1000.0, 2000.0, 2000.0);
        assert!(p.hold(900_000.0, 2016.0, 2016.0) <= Duration::from_millis(46));
        assert!(p.hold(5.0, 2032.0, 2032.0) <= Duration::from_millis(46));
    }

    fn tone(n: usize) -> impl Iterator<Item = [f32; 2]> { (0..n).map(|_| [0.5; 2]) }

    #[test]
    fn sound_survives_uneven_wifi_and_stays_close() {
        let mut r = Reserve::default();
        let mut out = vec![[0.0; 2]; 480];
        // Ten seconds, delivered in lumps of 100 ms although played every 10 ms.
        for i in 0..1000 { if i % 10 == 0 { r.push(tone(4800)) } r.pull(&mut out); }
        let early = r.gaps;
        for i in 0..1000 { if i % 10 == 0 { r.push(tone(4800)) } r.pull(&mut out); assert!(r.seconds() < 0.5); }
        assert!(early <= 3 && r.gaps - early <= 1, "gaps {early} then {}", r.gaps - early);
        // A second of sound arriving at once is caught up with, not played late.
        r.push(tone(48_000));
        assert!(r.seconds() < 0.5);
    }

    #[test]
    fn silence_is_not_a_gap_and_does_not_click() {
        let mut r = Reserve::default();
        r.push(tone(9600));
        r.end();
        let mut out = vec![[0.0; 2]; 14_400];
        r.pull(&mut out);
        assert_eq!(r.gaps, 0);
        assert!(out.windows(2).all(|w| (w[1][0] - w[0][0]).abs() < 0.01));
        assert_eq!(out.last(), Some(&[0.0; 2]));
    }
}
