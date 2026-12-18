//! Tiến độ tải / copy của từng mục cập nhật: script ghi `progress.json` {stage, bytes, total},
//! Rust poll, tính tốc độ (làm mượt) + thời gian còn lại, giới hạn tần suất rồi gửi sự kiện "updprogress".
use serde::Serialize;
use serde_json::Value;
use std::time::{Duration, Instant};

/// Khoảng tối thiểu giữa hai lần gửi (≈ 4–5 lần/giây).
pub const MIN_INTERVAL: Duration = Duration::from_millis(220);
/// Hệ số làm mượt tốc độ (EMA): mẫu mới chiếm 30%.
const ALPHA: f64 = 0.3;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpProgress {
    pub key: String,
    /// "download" | "verify" | "extract" | "copy" | "install"
    pub stage: String,
    /// None = không xác định (thanh chạy vô hạn, không bịa số).
    pub percent: Option<f32>,
    pub bytes: u64,
    pub total: u64,
    /// Byte/giây đã làm mượt.
    pub speed: f64,
    /// Giây còn lại (chỉ khi biết tổng và tốc độ > 0).
    pub eta: Option<u64>,
}

/// Nội dung `progress.json` do script ghi: (giai đoạn, byte, tổng, ms đã trôi qua theo đồng hồ của script). Trả None nếu file dở dang / sai dạng.
pub fn parse(v: &Value) -> Option<(String, u64, u64, u64)> {
    let stage = v.get("stage")?.as_str()?.to_string();
    if !matches!(stage.as_str(), "download" | "verify" | "extract" | "copy") { return None; }
    let num = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x >= 0.0).map(|x| x as u64).unwrap_or(0);
    Some((stage, num("bytes"), num("total"), num("ms")))
}

pub struct Tracker {
    key: String,
    stage: String,
    speed: f64,
    last_bytes: u64,
    last_at: Instant,
    last_emit: Option<Instant>,
}

impl Tracker {
    pub fn new(key: &str) -> Self {
        Tracker { key: key.to_string(), stage: String::new(), speed: 0.0, last_bytes: 0, last_at: Instant::now(), last_emit: None }
    }

    /// Nhận một mẫu; trả Some khi cần gửi lên giao diện (đổi giai đoạn, xong, hoặc đủ khoảng thời gian).
    pub fn update(&mut self, stage: &str, bytes: u64, total: u64, elapsed_ms: u64, now: Instant) -> Option<UpProgress> {
        let changed = self.stage != stage;
        if changed {
            self.stage = stage.to_string();
            self.speed = 0.0;
            self.last_bytes = bytes;
            self.last_at = now;
        }
        // Giai đoạn không đo được (kiểm tra, giải nén): chỉ báo một lần khi bắt đầu, không phát lặp.
        if !changed && total == 0 && bytes == 0 { return None; }
        let finished = total > 0 && bytes >= total;
        let due = self.last_emit.map(|t| now.duration_since(t) >= MIN_INTERVAL).unwrap_or(true);
        if !changed && !due && !finished { return None; }
        let dt = now.duration_since(self.last_at).as_secs_f64();
        if !changed && dt > 0.0 {
            let inst = bytes.saturating_sub(self.last_bytes) as f64 / dt;
            self.speed = if self.speed <= 0.0 { inst } else { ALPHA * inst + (1.0 - ALPHA) * self.speed };
            self.last_bytes = bytes;
            self.last_at = now;
        }
        self.last_emit = Some(now);
        Some(self.snapshot(bytes, total, elapsed_ms))
    }

    fn snapshot(&self, bytes: u64, total: u64, elapsed_ms: u64) -> UpProgress {
        // Chưa có mẫu tức thời (thao tác xong trong một nhịp poll): dùng tốc độ trung bình theo đồng hồ của script.
        let speed = if self.speed > 0.0 { self.speed } else if elapsed_ms > 0 { bytes as f64 * 1000.0 / elapsed_ms as f64 } else { 0.0 };
        let percent = if total > 0 { Some(((bytes as f64 / total as f64) * 100.0).min(100.0) as f32) } else { None };
        let eta = if total > bytes && speed > 1.0 { Some(((total - bytes) as f64 / speed).ceil() as u64) } else { None };
        UpProgress { key: self.key.clone(), stage: self.stage.clone(), percent, bytes, total, speed, eta }
    }
}

/// Trạng thái không xác định cho một giai đoạn (vd. "install").
pub fn indeterminate(key: &str, stage: &str) -> UpProgress {
    UpProgress { key: key.to_string(), stage: stage.to_string(), ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(t0: Instant, ms: u64) -> Instant { t0 + Duration::from_millis(ms) }

    #[test]
    fn parses_progress_file() {
        assert_eq!(parse(&json!({ "stage": "download", "bytes": 10, "total": 100 })), Some(("download".into(), 10, 100, 0)));
        assert_eq!(parse(&json!({ "stage": "verify" })), Some(("verify".into(), 0, 0, 0)));
        assert_eq!(parse(&json!({ "stage": "copy", "bytes": 5, "total": 5, "ms": 40 })), Some(("copy".into(), 5, 5, 40)));
        assert_eq!(parse(&json!({ "stage": "hack", "bytes": 1 })), None);
        assert_eq!(parse(&json!({ "bytes": 1 })), None);
        assert_eq!(parse(&json!({ "stage": "copy", "bytes": -5, "total": "x" })), Some(("copy".into(), 0, 0, 0)));
    }

    #[test]
    fn first_sample_emits_then_throttles() {
        let t0 = Instant::now();
        let mut t = Tracker::new("k");
        let first = t.update("download", 0, 1000, 0, t0).unwrap();
        assert_eq!(first.percent, Some(0.0));
        assert!(t.update("download", 10, 1000, 0, at(t0, 50)).is_none());
        assert!(t.update("download", 20, 1000, 0, at(t0, 200)).is_none());
        assert!(t.update("download", 30, 1000, 0, at(t0, 250)).is_some());
    }

    #[test]
    fn computes_percent_speed_and_eta() {
        let t0 = Instant::now();
        let mut t = Tracker::new("k");
        t.update("download", 0, 10_000_000, 0, t0);
        let p = t.update("download", 1_000_000, 10_000_000, 0, at(t0, 1000)).unwrap();
        assert_eq!(p.percent, Some(10.0));
        assert!((p.speed - 1_000_000.0).abs() < 1.0);
        assert_eq!(p.eta, Some(9));
    }

    #[test]
    fn speed_is_smoothed() {
        let t0 = Instant::now();
        let mut t = Tracker::new("k");
        t.update("copy", 0, 100_000_000, 0, t0);
        t.update("copy", 1_000_000, 100_000_000, 0, at(t0, 1000));
        let p = t.update("copy", 11_000_000, 100_000_000, 0, at(t0, 2000)).unwrap(); // mẫu tức thời 10 MB/s
        assert!(p.speed > 1_000_000.0 && p.speed < 10_000_000.0, "speed {}", p.speed);
    }

    #[test]
    fn instant_operation_uses_script_clock_for_speed() {
        let t0 = Instant::now();
        let mut t = Tracker::new("k");
        let p = t.update("copy", 200_000_000, 200_000_000, 800, t0).unwrap(); // 200 MB trong 0,8 s
        assert!((p.speed - 250_000_000.0).abs() < 1.0);
        assert_eq!(p.percent, Some(100.0));
    }

    #[test]
    fn unknown_total_is_indeterminate_not_invented() {
        let t0 = Instant::now();
        let mut t = Tracker::new("k");
        let p = t.update("extract", 0, 0, 0, t0).unwrap();
        assert_eq!(p.percent, None);
        assert_eq!(p.eta, None);
        assert_eq!(indeterminate("k", "install").percent, None);
    }

    #[test]
    fn indeterminate_stage_is_reported_once() {
        let t0 = Instant::now();
        let mut t = Tracker::new("k");
        assert!(t.update("verify", 0, 0, 0, t0).is_some());
        assert!(t.update("verify", 0, 0, 0, at(t0, 500)).is_none());
        assert!(t.update("verify", 0, 0, 0, at(t0, 900)).is_none());
    }

    #[test]
    fn stage_change_resets_speed_and_always_emits() {
        let t0 = Instant::now();
        let mut t = Tracker::new("k");
        t.update("download", 0, 100, 0, t0);
        t.update("download", 50, 100, 0, at(t0, 1000));
        let p = t.update("copy", 0, 500, 0, at(t0, 1010)).unwrap();
        assert_eq!(p.stage, "copy");
        assert_eq!(p.speed, 0.0);
    }

    #[test]
    fn completion_is_never_throttled_and_percent_capped() {
        let t0 = Instant::now();
        let mut t = Tracker::new("k");
        t.update("download", 0, 100, 0, t0);
        let p = t.update("download", 150, 100, 0, at(t0, 10)).unwrap();
        assert_eq!(p.percent, Some(100.0));
        assert_eq!(p.eta, None);
    }
}
