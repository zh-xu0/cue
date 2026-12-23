pub fn clock(t: f64) -> String { let t = t.max(0.0); let cs = (t * 100.0).round() as u64; format!("{}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100) }
