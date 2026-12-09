/// SteamVR supplies the receiver/slot serial. An empty target means the complete queue.
pub fn queue_target(link: &str) -> Option<&str> {
    let tail = link.strip_prefix("openhouse://update-dongles")?;
    let tail = tail.strip_prefix('/').unwrap_or(tail);
    if tail.is_empty() {
        return Some("");
    }
    let id = tail.strip_prefix("?device=")?;
    (!id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.')))
    .then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_valid_update_url_can_open_the_queue() {
        assert_eq!(queue_target("openhouse://update-dongles"), Some(""));
        assert_eq!(
            queue_target("openhouse://update-dongles/?device=LHR-A28"),
            Some("LHR-A28")
        );
        for tail in ["s", "?device=", "?device=A&B", "?device=../A", "?other=A"] {
            assert_eq!(
                queue_target(&format!("openhouse://update-dongles{tail}")),
                None
            );
        }
    }
}
