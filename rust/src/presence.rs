//! Opt-in Discord Rich Presence over the local Windows IPC pipe only.
//! The worker has no access to the Plex session or the playback URL.
use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Pipes::PeekNamedPipe;

pub(super) fn valid_id(id: &str) -> bool {
    (17..=20).contains(&id.len())
        && !id.starts_with('0')
        && id.bytes().all(|n| n.is_ascii_digit())
        && id.parse::<u64>().is_ok()
}

fn label(name: &str) -> Option<String> {
    let mut name = name.trim().replace(char::is_control, " ");
    if name.starts_with('/')
        || name.contains("://")
        || name.contains('\\')
        || name.to_ascii_lowercase().contains("token=")
    {
        return None;
    }
    let mut end = name.len().min(120);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name.truncate(end);
    (name.chars().count() > 1).then_some(name)
}

fn activity(name: Option<&str>, paused: bool) -> Value {
    let details = name
        .and_then(label)
        .unwrap_or_else(|| "Minova Cinema".into());
    json!({"type":3, "details":details, "state": if paused {"Paused"} else {"Watching"}})
}

fn frame(pipe: &mut impl Write, opcode: u32, payload: &[u8]) -> io::Result<()> {
    let mut buffer = Vec::with_capacity(payload.len() + 8);
    buffer.extend(opcode.to_le_bytes());
    buffer.extend((payload.len() as u32).to_le_bytes());
    buffer.extend(payload);
    pipe.write_all(&buffer)
}

fn receive(pipe: &mut File) -> io::Result<Option<(u32, Vec<u8>)>> {
    // Don't wait indefinitely for a missing handshake or a partial response.
    let mut header = [0u8; 8];
    let mut count = 0;
    let mut available = 0;
    let success = unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            header.as_mut_ptr().cast(),
            8,
            &mut count,
            &mut available,
            std::ptr::null_mut(),
        )
    };
    if success == 0 {
        return Err(io::Error::last_os_error());
    }
    if count < 8 {
        return Ok(None);
    }
    let op = u32::from_le_bytes(header[..4].try_into().unwrap());
    let length = u32::from_le_bytes(header[4..].try_into().unwrap());
    if length > 65536 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if available < length + 8 {
        return Ok(None);
    }
    let mut body = vec![0; length as usize];
    pipe.read_exact(&mut header)?;
    pipe.read_exact(&mut body)?;
    Ok(Some((op, body)))
}

fn open(id: &str) -> io::Result<File> {
    for slot in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{slot}");
        // SECURITY_ANONYMOUS prevents the pipe server impersonating this client.
        if let Ok(mut pipe) = OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(0)
            .open(path)
        {
            frame(
                &mut pipe,
                0,
                &serde_json::to_vec(&json!({"v":1,"client_id":id}))?,
            )?;
            return Ok(pipe);
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

fn send(pipe: &mut impl Write, data: &Value, nonce: &mut u64) -> io::Result<()> {
    *nonce += 1;
    let request = json!({
        "cmd":"SET_ACTIVITY",
        "args":{"pid":std::process::id(), "activity":data},
        "nonce":nonce.to_string()
    });
    frame(pipe, 1, &serde_json::to_vec(&request)?)
}

fn run(id: String, rx: Receiver<Value>) {
    let Ok(mut current) = rx.recv() else { return };
    let mut nonce = 0;
    loop {
        if let Ok(mut pipe) = open(&id) {
            let start = Instant::now();
            let mut ready = false;
            loop {
                match rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(value) => {
                        current = value;
                        if ready && send(&mut pipe, &current, &mut nonce).is_err() {
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        if ready {
                            let _ = send(&mut pipe, &Value::Null, &mut nonce);
                        }
                        return;
                    }
                    Err(RecvTimeoutError::Timeout) => (),
                }
                if !ready && start.elapsed() > Duration::from_secs(3) {
                    break;
                }
                match receive(&mut pipe) {
                    Ok(None) => (),
                    Ok(Some((3, body))) => {
                        if frame(&mut pipe, 4, &body).is_err() {
                            break;
                        }
                    }
                    Ok(Some((1, body))) => {
                        let Ok(event) = serde_json::from_slice::<Value>(&body) else {
                            break;
                        };
                        if event["evt"] == "ERROR" {
                            break;
                        }
                        if !ready && event["evt"] == "READY" {
                            ready = true;
                            if send(&mut pipe, &current, &mut nonce).is_err() {
                                break;
                            }
                        }
                    }
                    Ok(Some((4, _))) => (),
                    _ => break,
                }
            }
        }
        match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(value) => current = value,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => (),
        }
    }
}

pub(super) struct Client {
    tx: Sender<Value>,
    paused: Option<bool>,
}
impl Client {
    pub fn start(enabled: bool, id: &str) -> Option<Self> {
        if !enabled || !valid_id(id) {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        let id = id.to_owned();
        std::thread::Builder::new()
            .name("Discord presence".into())
            .spawn(move || run(id, rx))
            .ok()?;
        Some(Self { tx, paused: None })
    }
    pub fn update(&mut self, paused: bool, name: Option<&str>) {
        // A playback host only plays one item.
        if self.paused != Some(paused) {
            let _ = self.tx.send(activity(name, paused));
            self.paused = Some(paused);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_application_id_only() {
        assert!(valid_id("123456789012345678"));
        for bad in [
            "",
            "00000000000000000",
            "18446744073709551616",
            "123456789098765432.x",
        ] {
            assert!(!valid_id(bad));
        }
        assert!(Client::start(false, "123456789012345678").is_none());
    }
    #[test]
    fn no_private_location_or_credential_in_activity() {
        let private = activity(None, false);
        for bad in [
            r"C:\Users\me\Private.mkv",
            "https://library.invalid/v",
            "/video?X-Plex-Token=x",
            "/videos/private.mkv",
        ] {
            assert_eq!(activity(Some(bad), false), private);
        }
        assert_eq!(activity(Some("A show"), true)["state"], "Paused");
        assert!(label(&"🎞".repeat(90)).unwrap().len() <= 120);
    }

    #[test]
    fn discord_frames_set_and_clear_activity_without_contacting_discord() {
        let mut nonce = 0;
        for value in [activity(Some("An episode"), false), Value::Null] {
            let mut output = Vec::new();
            send(&mut output, &value, &mut nonce).unwrap();
            assert_eq!(output[..4], 1u32.to_le_bytes());
            assert_eq!(output[4..8], ((output.len() - 8) as u32).to_le_bytes());
            let packet: Value = serde_json::from_slice(&output[8..]).unwrap();
            assert_eq!(packet["cmd"], "SET_ACTIVITY");
            assert_eq!(packet["args"]["activity"], value);
            assert_eq!(packet["nonce"], nonce.to_string());
        }
    }
}
