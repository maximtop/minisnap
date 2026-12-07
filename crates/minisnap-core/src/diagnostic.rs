use std::io::Read;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

/// Upper bound on the child diagnostics kept for the log or an error message.
pub(crate) const MAX_DIAGNOSTIC_BYTES: usize = 8192;
/// Size of one read from a child's diagnostic pipe.
const DIAGNOSTIC_CHUNK_SIZE: usize = 4096;

/// Bytes shared between a diagnostic reader and its owner.
pub(crate) type DiagnosticText = Arc<Mutex<Vec<u8>>>;

/// Build an empty diagnostic buffer.
pub(crate) fn new_text() -> DiagnosticText {
    Arc::new(Mutex::new(Vec::new()))
}

/// Lock a diagnostic buffer, recovering from a poisoned lock.
pub(crate) fn lock(text: &Mutex<Vec<u8>>) -> MutexGuard<'_, Vec<u8>> {
    text.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Decode the kept diagnostics.
///
/// A malformed byte becomes the replacement character and the text after it is
/// kept; an incomplete trailing character is dropped, so a character split
/// across two pipe reads stays whole once its last byte arrives.
pub(crate) fn text(text: &Mutex<Vec<u8>>) -> String {
    let bytes = lock(text);
    let mut decoded = String::with_capacity(bytes.len());
    let mut rest: &[u8] = &bytes;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                decoded.push_str(valid);
                break;
            }
            Err(err) => {
                decoded.push_str(&String::from_utf8_lossy(&rest[..err.valid_up_to()]));
                match err.error_len() {
                    Some(invalid) => {
                        decoded.push(char::REPLACEMENT_CHARACTER);
                        rest = &rest[err.valid_up_to() + invalid..];
                    }
                    None => break,
                }
            }
        }
    }
    decoded
}

/// Drain a child pipe into a bounded buffer on a named thread.
///
/// The drain keeps the head of the output within [`MAX_DIAGNOSTIC_BYTES`] and
/// decodes it only when the text is read, so a character split across two
/// reads stays whole. A reader that cannot start returns `None`; the caller
/// keeps the empty buffer.
pub(crate) fn spawn(
    mut reader: impl Read + Send + 'static,
    text: DiagnosticText,
    thread_name: &str,
) -> Option<JoinHandle<()>> {
    std::thread::Builder::new()
        .name(thread_name.to_string())
        .spawn(move || {
            let mut chunk = [0u8; DIAGNOSTIC_CHUNK_SIZE];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => append(&text, &chunk[..read]),
                }
            }
        })
        .ok()
}

/// Append one chunk while the kept bytes stay within the limit.
fn append(text: &Mutex<Vec<u8>>, chunk: &[u8]) {
    let mut guard = lock(text);
    let room = MAX_DIAGNOSTIC_BYTES.saturating_sub(guard.len());
    guard.extend_from_slice(&chunk[..chunk.len().min(room)]);
}

#[cfg(test)]
#[path = "diagnostic_tests.rs"]
mod tests;
