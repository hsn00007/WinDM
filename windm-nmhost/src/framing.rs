//! Chrome/Firefox Native Messaging wire framing: a 4-byte native-endian
//! length prefix followed by that many bytes of UTF-8 JSON. This part is
//! Google's/Mozilla's own public, documented protocol — not specific to any
//! other download manager, and shared by every native messaging host.

use byteorder::{NativeEndian, ReadBytesExt, WriteBytesExt};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Chrome's own cap on a single message *from the host*.
const MAX_OUTGOING_MESSAGE_BYTES: u32 = 1024 * 1024;

/// Reads one framed message, or `Ok(None)` on a clean EOF (the browser
/// closed the pipe, which happens when the extension disconnects).
pub async fn read_message<R: AsyncRead + Unpin, T: DeserializeOwned>(
    reader: &mut R,
) -> io::Result<Option<T>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = ReadBytesExt::read_u32::<NativeEndian>(&mut &len_buf[..])?;
    let mut buf = vec![0u8; len as usize];
    reader.read_exact(&mut buf).await?;
    let value = serde_json::from_slice(&buf)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some(value))
}

/// Writes one framed message. Fails loudly if it would exceed Chrome's
/// outgoing size cap rather than silently truncating or corrupting the
/// stream for every message after it.
pub async fn write_message<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    value: &T,
) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if bytes.len() as u64 > MAX_OUTGOING_MESSAGE_BYTES as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("outgoing message is {} bytes, over Chrome's {MAX_OUTGOING_MESSAGE_BYTES}-byte cap", bytes.len()),
        ));
    }
    let mut len_buf = Vec::with_capacity(4);
    WriteBytesExt::write_u32::<NativeEndian>(&mut len_buf, bytes.len() as u32)?;
    writer.write_all(&len_buf).await?;
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[tokio::test]
    async fn round_trips_a_message() {
        let mut buf = Vec::new();
        write_message(&mut buf, &json!({"type": "ping"})).await.unwrap();

        let mut cursor = std::io::Cursor::new(buf);
        let msg: Value = read_message(&mut cursor).await.unwrap().unwrap();
        assert_eq!(msg, json!({"type": "ping"}));
    }

    #[tokio::test]
    async fn clean_eof_on_empty_input() {
        let mut cursor = std::io::Cursor::new(Vec::<u8>::new());
        let msg: Option<Value> = read_message(&mut cursor).await.unwrap();
        assert!(msg.is_none());
    }

    #[tokio::test]
    async fn refuses_oversized_outgoing_message() {
        let huge = "x".repeat(MAX_OUTGOING_MESSAGE_BYTES as usize + 1);
        let mut buf = Vec::new();
        let err = write_message(&mut buf, &json!({"type": "progress", "blob": huge})).await;
        assert!(err.is_err());
    }
}
