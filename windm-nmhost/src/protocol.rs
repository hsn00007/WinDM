//! `docs/native-messaging-protocol.md` message types. These are the shared
//! `windm-core::ipc` types, framed here per Chrome/Firefox's Native
//! Messaging wire format; WinDM's local control server uses the same
//! types over a different (newline-delimited) framing.

pub use windm_core::ipc::{Request as Incoming, Response as Outgoing};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_download_message() {
        let json = r#"{"type":"download","id":"d1","url":"https://x/y","filename":null,"directory":null,"connections":null}"#;
        let msg: Incoming = serde_json::from_str(json).unwrap();
        match msg {
            Incoming::Download { id, url, .. } => {
                assert_eq!(id, "d1");
                assert_eq!(url, "https://x/y");
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn parses_cancel_and_ping() {
        let cancel: Incoming = serde_json::from_str(r#"{"type":"cancel","id":"d1"}"#).unwrap();
        assert!(matches!(cancel, Incoming::Cancel { id } if id == "d1"));
        let ping: Incoming = serde_json::from_str(r#"{"type":"ping"}"#).unwrap();
        assert!(matches!(ping, Incoming::Ping));
    }

    #[test]
    fn serializes_progress_with_tag() {
        let msg = Outgoing::Progress { id: "d1".into(), downloaded: 10, total_size: Some(100) };
        let v = serde_json::to_value(&msg).unwrap();
        assert_eq!(v["type"], "progress");
        assert_eq!(v["downloaded"], 10);
    }
}
