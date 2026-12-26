//! 时钟：动画的时间源（毫秒）。
//!
//! 动画层只认"毫秒时间戳"，具体怎么来由调用方决定：
//! 运行时用 [`SystemClock`]（单调，不受系统时间跳变影响），
//! 回归与测试用 [`FrozenClock`]（冻结在 3500ms，与 Chromium 虚拟时间对齐）。

/// 动画时间源。
pub trait Clock {
    /// 当前时间（毫秒）。
    fn now_ms(&self) -> f64;
}

/// 单调时钟：进程内不随系统时间跳变。
#[derive(Debug)]
pub struct SystemClock {
    origin: std::time::Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            origin: std::time::Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> f64 {
        self.origin.elapsed().as_secs_f64() * 1000.0
    }
}

/// 冻结时钟：回归与测试用。
#[derive(Debug, Clone, Copy)]
pub struct FrozenClock {
    ms: f64,
}

impl FrozenClock {
    /// 冻结在指定时刻。
    pub const fn at(ms: f64) -> Self {
        Self { ms }
    }

    pub fn set(&mut self, ms: f64) {
        self.ms = ms;
    }

    pub fn advance(&mut self, delta_ms: f64) {
        self.ms += delta_ms;
    }
}

impl Clock for FrozenClock {
    fn now_ms(&self) -> f64 {
        self.ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_clock_is_stable_and_advanceable() {
        let mut clock = FrozenClock::at(3500.0);
        assert_eq!(clock.now_ms(), 3500.0);
        clock.advance(16.0);
        assert_eq!(clock.now_ms(), 3516.0);
        clock.set(0.0);
        assert_eq!(clock.now_ms(), 0.0);
    }

    #[test]
    fn system_clock_is_monotonic() {
        let clock = SystemClock::new();
        let first = clock.now_ms();
        let second = clock.now_ms();
        assert!(second >= first);
        assert!(first >= 0.0);
    }
}
