//! Bounded in-memory history for the desktop bar. File tracing is independent.
use super::{LogEntry, LogKind};
use std::{collections::VecDeque, mem::size_of, ops::Deref};

#[derive(Debug)]
pub struct SessionLog {
    entries: VecDeque<LogEntry>,
    text_bytes: usize,
}

impl Default for SessionLog {
    fn default() -> Self {
        Self {
            // Evict before pushing so the ring never grows beyond this allocation.
            entries: VecDeque::with_capacity(Self::MAX_ENTRIES),
            text_bytes: 0,
        }
    }
}

// The view, clipboard and tests may inspect the entries, but only push/clear
// below may change them or their allocation accounting.
impl Deref for SessionLog {
    type Target = VecDeque<LogEntry>;

    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl SessionLog {
    pub const MAX_ENTRIES: usize = 500;
    pub const MAX_BYTES: usize = 2_000_000;
    const TRUNCATED: &str = "… [truncated]";

    fn ring_bytes(&self) -> usize {
        size_of::<Self>() + self.entries.capacity() * size_of::<LogEntry>()
    }

    /// Retained queue and string storage, excluding allocator metadata and
    /// temporary copies made for painting or the clipboard.
    pub fn storage_bytes(&self) -> usize {
        self.ring_bytes() + self.text_bytes
    }

    /// Returns true if any indices shifted. Only the log copy is shortened.
    pub(crate) fn push(&mut self, kind: LogKind, mut text: String) -> bool {
        let budget = Self::MAX_BYTES - self.ring_bytes();
        if text.len() > budget {
            let mut end = budget - Self::TRUNCATED.len();
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push_str(Self::TRUNCATED);
        }
        // A short message may have come from a much larger reusable buffer.
        // Round-tripping through Box<str> drops all spare capacity.
        let text = text.into_boxed_str().into_string();
        let mut evicted = false;
        while self.entries.len() >= Self::MAX_ENTRIES || self.text_bytes + text.capacity() > budget
        {
            let old = self.entries.pop_front().expect("one entry always fits");
            self.text_bytes -= old.text.capacity();
            evicted = true;
        }
        self.text_bytes += text.capacity();
        self.entries.push_back(LogEntry { kind, text });
        debug_assert!(self.storage_bytes() <= Self::MAX_BYTES);
        evicted
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.text_bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_accounting(log: &SessionLog) {
        let bytes: usize = log.iter().map(|entry| entry.text.capacity()).sum();
        assert_eq!(log.storage_bytes(), log.ring_bytes() + bytes);
        assert!(log.storage_bytes() <= 2_000_000);
        assert!(log.len() <= 500);
    }

    #[test]
    fn session_log_keeps_exactly_the_latest_500() {
        let mut log = SessionLog::default();
        for i in 0..500 {
            assert!(!log.push(LogKind::Status, format!("event {i}")));
        }
        assert_eq!(log.len(), 500);
        assert_eq!(log.front().unwrap().text, "event 0");
        assert!(log.push(LogKind::Error, "event 500".into()));
        assert_eq!(log.len(), 500);
        assert_eq!(log.front().unwrap().text, "event 1");
        assert_eq!(log.back().unwrap().text, "event 500");
        assert_accounting(&log);
    }

    #[test]
    fn session_log_byte_limit_is_inclusive_and_evicts_multiple_entries() {
        let mut log = SessionLog::default();
        let budget = 2_000_000 - log.ring_bytes();
        log.push(LogKind::User, "甲".into());
        log.push(LogKind::Reply, "乙".into());
        assert!(!log.push(LogKind::Status, "x".repeat(budget - 6)));
        assert_eq!(log.storage_bytes(), 2_000_000);
        assert!(log.push(LogKind::Warning, "a".into()));
        assert_eq!(log.front().unwrap().text, "乙");
        assert_eq!(log.storage_bytes(), 2_000_000 - 2);
        assert!(log.push(LogKind::Reply, "新记录".into()));
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].text, "a");
        assert_eq!(log[1].text, "新记录");
        assert_accounting(&log);
    }

    #[test]
    fn session_log_oversize_utf8_and_clear_are_safe() {
        let mut log = SessionLog::default();
        log.push(LogKind::Warning, "before".into());
        let text = "操作成功🙂".repeat(150_000);
        assert!(log.push(LogKind::Reply, text.clone()));
        assert_eq!(log.len(), 1);
        let kept = log[0].text.strip_suffix(SessionLog::TRUNCATED).unwrap();
        assert!(text.starts_with(kept));
        assert!(log.storage_bytes() >= 2_000_000 - 3);
        assert_accounting(&log);
        log.clear();
        assert!(log.is_empty());
        assert_eq!(log.storage_bytes(), log.ring_bytes());
        let mut reused = String::with_capacity(4_000_000);
        reused.push_str("短句");
        log.push(LogKind::Status, reused);
        assert_eq!(log.text_bytes, "短句".len());
        assert_accounting(&log);
    }

    #[test]
    fn session_log_long_run_stays_bounded() {
        let mut log = SessionLog::default();
        for i in 0..100_000 {
            let text = if i % 113 == 0 {
                "长消息".repeat(55_000)
            } else {
                i.to_string()
            };
            log.push(LogKind::Status, text);
            assert!(log.len() <= 500);
            assert!(log.storage_bytes() <= 2_000_000);
            if i % 257 == 0 {
                assert_accounting(&log);
            }
        }
        assert_eq!(log.back().unwrap().text, "99999");
        assert_accounting(&log);
    }
}
