//! Translate a lyric document onto its original line times using verified text anchors.
use serde_json::Value;

fn lines(text: &str) -> Option<Vec<(f64, &str)>> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let Some((stamp, body)) = line.trim().strip_prefix('[').and_then(|line| line.split_once(']')) else { continue; };
        let Some((minutes, seconds)) = stamp.split_once(':') else { continue; };
        let Ok(minutes) = minutes.parse::<u32>() else { continue; };
        let seconds = seconds.parse::<f64>().ok()?;
        if !(0.0..60.0).contains(&seconds) || body.trim().is_empty() { continue; }
        rows.push((f64::from(minutes) * 60.0 + seconds, body.trim()));
        if rows.len() > 1024 { return None; }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(rows)
}

pub(crate) fn has_line_times(text: &str) -> bool {
    lines(text).is_some_and(|rows| !rows.is_empty())
}

fn key(text: &str) -> String {
    text.chars().filter(|ch| ch.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub(crate) fn translation(original: &Value, alternate: &Value) -> Option<String> {
    let original = lines(original["text"].as_str()?)?;
    let anchor = lines(alternate["text"].as_str()?)?;
    let translated = lines(alternate["translation"].as_str()?)?;
    if original.len() < 4 || original.len() != anchor.len() { return None; }
    if original.windows(2).any(|rows| rows[0].0 == rows[1].0)
        || anchor.windows(2).any(|rows| rows[0].0 == rows[1].0) { return None; }
    let shift = original[0].0 - anchor[0].0;
    if shift.abs() > 3.0 || original.iter().zip(&anchor).any(|(a, b)| {
        let left = key(a.1);
        left.is_empty() || left != key(b.1) || (a.0 - b.0 - shift).abs() > 0.6
    }) { return None; }
    let mut placed = Vec::new();
    for ((time, _), (at, _)) in original.iter().zip(&anchor) {
        let start = translated.partition_point(|line| line.0 < at - 0.15);
        let end = translated.partition_point(|line| line.0 <= at + 0.15);
        if end == start + 1 {
            let centis = (time * 100.0).round() as u64;
            placed.push(format!("[{:02}:{:02}.{:02}]{}", centis / 6000, centis / 100 % 60,
                centis % 100, translated[start].1));
        }
    }
    (placed.len() * 5 >= original.len() * 4).then(|| placed.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn translation_keeps_original_times_and_rejects_a_different_timing_sequence() {
        let original = json!({"text":"[00:04]One\n[00:06]Two\n[00:08]Three\n[00:10]Four"});
        let mut alternate = json!({"text":"[00:05]One\n[00:07]Two\n[00:09]Three\n[00:11]Four",
            "translation":"[00:05]一\n[00:07]二\n[00:09]三\n[00:11]四"});
        assert_eq!(translation(&original, &alternate).unwrap(), "[00:04.00]一\n[00:06.00]二\n[00:08.00]三\n[00:10.00]四");
        alternate["text"] = json!("[00:05]One\n[00:07]Two\n[00:09]Three\n[00:17]Four");
        assert!(translation(&original, &alternate).is_none());
    }
}
