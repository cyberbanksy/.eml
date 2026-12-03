//! WebSocket client for a browser on this machine: Chrome's DevTools endpoint on
//! Windows, and Firefox's WebDriver BiDi endpoint everywhere.

use std::net::TcpStream;
use std::time::Duration;

use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

use crate::error::{Error, Result};

/// Screenshots of long emails arrive as one large base64 message; cap, don't disable.
pub(crate) const MAX_MESSAGE_BYTES: usize = 256 * 1024 * 1024;

pub(crate) fn closed() -> Error {
    Error::Cdp("browser connection closed".into())
}

pub(crate) struct Ws(WebSocket<TcpStream>);

/// Connect to `ws://127.0.0.1:{port}{path}`. Only the loopback address is ever used.
pub(crate) fn connect(port: u16, path: &str, timeout: Duration) -> Result<Ws> {
    let stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(timeout))?;
    // A browser that stops reading fails the job instead of hanging it.
    stream.set_write_timeout(Some(timeout))?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));
    let (ws, _) = tungstenite::client::client_with_config(
        format!("ws://127.0.0.1:{port}{path}"),
        stream,
        Some(config),
    )
    .map_err(|e| Error::Cdp(format!("browser handshake failed: {e}")))?;
    Ok(Ws(ws))
}

fn is_timeout(err: &tungstenite::Error) -> bool {
    matches!(err, tungstenite::Error::Io(e)
        if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut))
}

impl Ws {
    pub(crate) fn send(&mut self, text: &str) -> Result<()> {
        self.0.send(Message::text(text)).map_err(|_| closed())
    }

    /// Next text message, or `None` if nothing arrived within `timeout`.
    pub(crate) fn recv(&mut self, timeout: Duration) -> Result<Option<String>> {
        self.0.get_ref().set_read_timeout(Some(timeout))?;
        loop {
            match self.0.read() {
                Ok(Message::Text(text)) => return Ok(Some(text.to_string())),
                Ok(Message::Close(_)) => return Err(closed()),
                Ok(_) => continue,
                Err(e) if is_timeout(&e) => return Ok(None),
                Err(_) => return Err(closed()),
            }
        }
    }

    pub(crate) fn close(mut self) {
        let _ = self.0.close(None);
    }
}
