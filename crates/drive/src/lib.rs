//! A shared ledger's slots in Google Drive (`docs/PLAN.md`, "Sync").
//!
//! One person's app makes a folder holding a fixed number of empty files — the slots — and
//! shares it; every device claims one slot, writes only that one, and reads the rest. This
//! crate is the Drive end of that: [`Drive`] reads and writes slots for
//! [`mt_sync::transport::Slots`], and sets up a new ledger's folder and shares it.
//!
//! The app signs in natively and hands over an access token for the `drive.file` scope, the
//! only one a phone app can ask for without Google's yearly security assessment. Under it the
//! app reaches only files it made or the person picked in Google's picker, which is why the
//! slots are made up front and the person joining picks them all. The token is held in memory
//! for one [`Drive`], never written, printed or logged; when Google refuses it,
//! [`DriveError::SignIn`] tells the app to sign in again.
//!
//! Every slot is ciphertext sealed by `mt-sync` before it gets here, so Drive, and anyone it
//! lets in, sees nothing of the ledger. Nothing is retried here, with one exception: a large
//! slot goes up in pieces, and a piece cut off is sent again from where Drive got to. Any
//! other failure leaves the sync's rows unsent, and the next sync tries again.

#![forbid(unsafe_code)]

use std::sync::Arc;
use std::time::Duration;

use mt_sync::invite::{FolderId, MAX_ID_BYTES, MAX_SLOTS};
use mt_sync::transport::{MAX_SLOT_BYTES, SlotId, Slots};
use serde::Deserialize;
use ureq::Agent;
use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use zeroize::Zeroizing;

/// How many slots a new ledger starts with, enough for a household's phones and computers;
/// more means the other person picks the new ones later.
pub const DEFAULT_SLOT_COUNT: usize = 8;

/// The name a new ledger's folder is given in the person's Drive.
pub const FOLDER_NAME: &str = "Moneytrack shared ledger";

/// Drive's API, and the address files' contents are uploaded to.
const API: &str = "https://www.googleapis.com/drive/v3";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3";

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
/// Slots hold sealed bytes, never anything Drive could preview or convert.
const SLOT_MIME: &str = "application/octet-stream";

/// The longest wait to connect, and for a whole call. A write never sends more than
/// [`UPLOAD_PIECE_BYTES`] in one call, so this asks about 100 kbit/s of a slow phone
/// connection; a read takes a whole slot in one call.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const CALL_TIMEOUT: Duration = Duration::from_secs(180);

/// The most a write sends in one call. A larger slot goes up as a resumable upload in pieces of
/// this size, so a slow connection only has to move one piece inside [`CALL_TIMEOUT`], and a
/// piece cut off is sent again from where Drive says it got to rather than from the start.
/// Drive wants every piece but the last to be a multiple of 256 KiB.
const UPLOAD_PIECE_BYTES: usize = 2 * 1024 * 1024;
/// How many times in a row one write picks an upload up again after a piece is cut off, or
/// makes no headway, before giving up; the next sync then starts a new upload. Any headway
/// starts the count again, so a long upload on a patchy connection is not given up on for
/// setbacks it recovered from.
const MOST_SETBACKS: usize = 3;
/// What Drive answers to a piece of a resumable upload that is not the last: "send more".
const RESUME_INCOMPLETE: u16 = 308;

/// The most of an error's body read, to tell a rate limit from a refusal.
const MOST_ERROR_BYTES: u64 = 16 * 1024;
/// The most of a reply describing a file read: an id and little else.
const MOST_METADATA_BYTES: u64 = 64 * 1024;

/// The longest email address accepted for sharing (RFC 5321's limit).
const MAX_EMAIL_BYTES: usize = 254;

/// Why Drive could not be read or written. Never carries the token or a slot's contents.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DriveError {
    /// Google refused the access token, which has expired or been revoked: sign in again.
    #[error("Google did not accept the sign-in; sign in again")]
    SignIn,
    /// The file is there but this sign-in may not reach it: the person has not picked it in
    /// Google's picker, or its owner stopped sharing it.
    #[error("this Google account cannot reach file {id}; pick it again")]
    NoAccess {
        /// The file.
        id: String,
    },
    /// No file by that id that this sign-in can see. Drive answers the same for a file that
    /// was deleted and for one this app may not reach — under `drive.file`, one not picked in
    /// Google's picker, or no longer shared — so picking it again is the first thing to try.
    #[error("Drive has no file {id} that this Google account can reach")]
    Missing {
        /// The file.
        id: String,
    },
    /// Drive asked for fewer calls for a while.
    #[error("Drive is busy; try again in a little while")]
    Busy,
    /// The Drive the file is stored in is full: its owner must free space before anything
    /// more is written there.
    #[error("the Google Drive holding the shared ledger is full")]
    StorageFull,
    /// A slot larger than any sync writes, so not read.
    #[error("file {id} is larger than {MAX_SLOT_BYTES} bytes, more than any slot holds")]
    TooLarge {
        /// The file.
        id: String,
    },
    /// Drive answered in a way this does not expect.
    #[error("Drive answered {status} when asked to {operation}")]
    Status {
        /// What was being done.
        operation: &'static str,
        /// The HTTP status.
        status: u16,
    },
    /// Drive could not be reached, or the connection failed part way.
    #[error("could not reach Drive to {operation}: {reason}")]
    Network {
        /// What was being done.
        operation: &'static str,
        /// What failed.
        reason: String,
    },
    /// What was handed over is not usable: an empty token, an id or an email address that
    /// could not be what it claims, or a reply from Drive that does not read.
    #[error("{reason}")]
    Invalid {
        /// What is wrong.
        reason: String,
    },
}

/// Drive, as one signed-in person sees it.
pub struct Drive {
    agent: Agent,
    /// `Bearer <token>`, wiped when dropped.
    authorization: Zeroizing<String>,
    api: String,
    upload: String,
}

impl core::fmt::Debug for Drive {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Drive(..)")
    }
}

/// A new ledger's folder and its slots, in the order made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFolder {
    /// The folder.
    pub folder: FolderId,
    /// Its empty slots.
    pub slots: Vec<SlotId>,
}

/// Drive's description of a file it made: its id.
#[derive(Deserialize)]
struct Made {
    id: String,
}

impl Drive {
    /// Drive as reached with `access_token`, a token for the `drive.file` scope from the app's
    /// own Google sign-in.
    ///
    /// # Errors
    /// [`DriveError::Invalid`] for an empty token or one that could not be sent in a header.
    pub fn new(access_token: &str) -> Result<Self, DriveError> {
        Self::at(access_token, API, UPLOAD)
    }

    /// As [`Drive::new`], against another address: the tests' own server.
    fn at(access_token: &str, api: &str, upload: &str) -> Result<Self, DriveError> {
        if access_token.is_empty() || !access_token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(invalid("the access token is empty or not one Google gives"));
        }
        let mut authorization = Zeroizing::new(String::with_capacity(access_token.len() + 7));
        authorization.push_str("Bearer ");
        authorization.push_str(access_token);
        Ok(Self {
            agent: agent(),
            authorization,
            api: api.to_owned(),
            upload: upload.to_owned(),
        })
    }

    /// Makes a new ledger's folder in the person's Drive, holding `slots` empty slots.
    ///
    /// # Errors
    /// [`DriveError::Invalid`] for no slots or more than [`MAX_SLOTS`], or for a reply that is
    /// not a usable id; otherwise as Drive answers. A folder made before a failure stays in
    /// the person's Drive, empty or part filled; nothing refers to it.
    pub fn make_folder(&self, slots: usize) -> Result<NewFolder, DriveError> {
        if slots == 0 || slots > MAX_SLOTS {
            return Err(invalid(format!(
                "a ledger has 1 to {MAX_SLOTS} slots, not {slots}"
            )));
        }
        let folder = self.make_file(
            "make the ledger's folder",
            &serde_json::json!({ "name": FOLDER_NAME, "mimeType": FOLDER_MIME }),
        )?;
        let mut made = Vec::with_capacity(slots);
        for n in 1..=slots {
            let slot = self.make_file(
                "make a slot",
                &serde_json::json!({
                    "name": format!("slot-{n}"),
                    "mimeType": SLOT_MIME,
                    "parents": [folder],
                }),
            )?;
            made.push(SlotId::new(slot));
        }
        Ok(NewFolder {
            folder: FolderId::new(folder),
            slots: made,
        })
    }

    /// Shares `folder` with the Google account at `email`, who may then read and write every
    /// slot in it once they pick them. Google emails them about it.
    ///
    /// # Errors
    /// [`DriveError::Invalid`] for an address that cannot be one; otherwise as Drive answers.
    pub fn share(&self, folder: &FolderId, email: &str) -> Result<(), DriveError> {
        check_email(email)?;
        let url = format!(
            "{}/files/{}/permissions?sendNotificationEmail=true",
            self.api,
            path_segment(folder.as_str())?
        );
        let body = serde_json::json!({ "role": "writer", "type": "user", "emailAddress": email });
        let response = self
            .agent
            .post(&url)
            .header("Authorization", self.authorization.as_str())
            .header("Content-Type", "application/json")
            .send(body.to_string().as_bytes())
            .map_err(|error| network("share the folder", &error))?;
        checked(response, "share the folder", folder.as_str()).map(|_| ())
    }

    /// Makes one file from `metadata` and returns its id.
    fn make_file(
        &self,
        operation: &'static str,
        metadata: &serde_json::Value,
    ) -> Result<String, DriveError> {
        let url = format!("{}/files?fields=id", self.api);
        let response = self
            .agent
            .post(&url)
            .header("Authorization", self.authorization.as_str())
            .header("Content-Type", "application/json")
            .send(metadata.to_string().as_bytes())
            .map_err(|error| network(operation, &error))?;
        let mut response = checked(response, operation, "new")?;
        let text = response
            .body_mut()
            .with_config()
            .limit(MOST_METADATA_BYTES)
            .read_to_string()
            .map_err(|error| network(operation, &error))?;
        let made: Made = serde_json::from_str(&text)
            .map_err(|_| invalid(format!("Drive's reply to {operation} has no file id")))?;
        check_id(&made.id)?;
        Ok(made.id)
    }
}

impl Slots for Drive {
    type Error = DriveError;

    /// Reads at most [`MAX_SLOT_BYTES`]: a larger file is refused unread, so a planted one
    /// cannot exhaust the phone. An empty slot, as made, reads as `None`.
    fn read(&self, slot: &SlotId) -> Result<Option<Vec<u8>>, DriveError> {
        const OPERATION: &str = "read a slot";
        let url = format!(
            "{}/files/{}?alt=media",
            self.api,
            path_segment(slot.as_str())?
        );
        let response = self
            .agent
            .get(&url)
            .header("Authorization", self.authorization.as_str())
            .call()
            .map_err(|error| network(OPERATION, &error))?;
        let mut response = checked(response, OPERATION, slot.as_str())?;
        let most = u64::try_from(MAX_SLOT_BYTES).unwrap_or(u64::MAX);
        let bytes = response
            .body_mut()
            .with_config()
            .limit(most)
            .read_to_vec()
            .map_err(|error| match error {
                ureq::Error::BodyExceedsLimit(_) => DriveError::TooLarge {
                    id: slot.as_str().to_owned(),
                },
                other => network(OPERATION, &other),
            })?;
        Ok((!bytes.is_empty()).then_some(bytes))
    }

    /// Replaces the slot's contents: in one call up to [`UPLOAD_PIECE_BYTES`], above that as a
    /// resumable upload in pieces. Drive keeps the old contents until the last piece arrives,
    /// so a write that fails part way leaves the slot as it was.
    fn write(&self, slot: &SlotId, bytes: &[u8]) -> Result<(), DriveError> {
        let segment = path_segment(slot.as_str())?;
        if bytes.len() <= UPLOAD_PIECE_BYTES {
            return self.write_whole(slot, &segment, bytes);
        }
        let session = self.start_upload(slot, &segment, bytes.len())?;
        self.send_pieces(slot, &session, bytes)
    }
}

/// Where a resumable upload stands after a call.
enum Progress {
    /// Drive has the whole slot.
    Done,
    /// Drive has this many bytes from the start and wants the rest.
    Received(usize),
    /// The call was cut off or Drive could not take it just then; asking how far it got may
    /// let the upload go on.
    Interrupted(DriveError),
}

impl Drive {
    /// Writes a slot small enough to go in one call.
    fn write_whole(&self, slot: &SlotId, segment: &str, bytes: &[u8]) -> Result<(), DriveError> {
        let url = format!("{}/files/{segment}?uploadType=media&fields=id", self.upload);
        let response = self
            .agent
            .patch(&url)
            .header("Authorization", self.authorization.as_str())
            .header("Content-Type", SLOT_MIME)
            .send(bytes)
            .map_err(|error| network(WRITE, &error))?;
        checked(response, WRITE, slot.as_str()).map(|_| ())
    }

    /// Opens a resumable upload of `total` bytes replacing the slot's contents, and returns
    /// the address its pieces go to.
    fn start_upload(
        &self,
        slot: &SlotId,
        segment: &str,
        total: usize,
    ) -> Result<String, DriveError> {
        const OPERATION: &str = "start writing a slot";
        let url = format!(
            "{}/files/{segment}?uploadType=resumable&fields=id",
            self.upload
        );
        let response = self
            .agent
            .patch(&url)
            .header("Authorization", self.authorization.as_str())
            .header("Content-Type", "application/json; charset=UTF-8")
            .header("X-Upload-Content-Type", SLOT_MIME)
            .header("X-Upload-Content-Length", total.to_string())
            .send(b"{}".as_slice())
            .map_err(|error| network(OPERATION, &error))?;
        let response = checked(response, OPERATION, slot.as_str())?;
        let session = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| invalid("Drive did not say where to send the slot's contents"))?;
        // The token goes with every piece, so the pieces may only go to Drive's own upload
        // address, whatever the reply says.
        if !session.starts_with(&format!("{}/", self.upload)) {
            return Err(invalid(
                "Drive named an upload address that is not Drive's own",
            ));
        }
        Ok(session.to_owned())
    }

    /// Sends `bytes` to an open upload piece by piece, picking up from where Drive says it got
    /// to after a piece is cut off, up to [`MOST_SETBACKS`] times in a row. A setback is not
    /// waited out: the next sync is the slower retry.
    fn send_pieces(&self, slot: &SlotId, session: &str, bytes: &[u8]) -> Result<(), DriveError> {
        let total = bytes.len();
        let mut from = 0;
        let mut setbacks = 0;
        let mut needs_asking = false;
        // The most Drive has said it holds. Only going past it counts as headway, so a Drive
        // that answers less than before cannot keep the count at nought and the loop going.
        let mut furthest = 0;
        loop {
            let was_asking = needs_asking;
            let progress = match bytes.get(from..) {
                Some(rest) if !rest.is_empty() && !needs_asking => {
                    let piece = rest.get(..UPLOAD_PIECE_BYTES).unwrap_or(rest);
                    let last = from + piece.len() - 1;
                    let range = format!("bytes {from}-{last}/{total}");
                    self.put_piece(slot, session, &range, piece)?
                }
                // After a piece was cut off, or once Drive has every byte but has not said it
                // is done: ask how much arrived.
                _ => self.put_piece(slot, session, &format!("bytes */{total}"), &[])?,
            };
            needs_asking = false;
            let setback = match progress {
                Progress::Done => return Ok(()),
                Progress::Received(received) if received > total => {
                    return Err(invalid("Drive says it has more of the slot than was sent"));
                }
                Progress::Received(received) if received > furthest => {
                    from = received;
                    furthest = received;
                    setbacks = 0;
                    continue;
                }
                // Ahead of the last piece sent, though no further than Drive said before.
                Progress::Received(received) if received > from => {
                    from = received;
                    continue;
                }
                // The answer to asking, after a setback already counted.
                Progress::Received(received) if was_asking => {
                    from = received;
                    continue;
                }
                // A piece sent and none of it kept.
                Progress::Received(received) => {
                    from = received;
                    DriveError::Status {
                        operation: WRITE,
                        status: RESUME_INCOMPLETE,
                    }
                }
                Progress::Interrupted(error) => {
                    needs_asking = true;
                    error
                }
            };
            setbacks += 1;
            if setbacks > MOST_SETBACKS {
                return Err(setback);
            }
        }
    }

    /// Sends one piece of an open upload, or with an empty body asks how much Drive has.
    fn put_piece(
        &self,
        slot: &SlotId,
        session: &str,
        content_range: &str,
        piece: &[u8],
    ) -> Result<Progress, DriveError> {
        // Drive's "send more" is a 308 with no address to go to: read it, never follow it.
        let sent = self
            .agent
            .put(session)
            .config()
            .max_redirects(0)
            .build()
            .header("Authorization", self.authorization.as_str())
            .header("Content-Range", content_range)
            .send(piece);
        let response = match sent {
            Ok(response) => response,
            Err(error) => return Ok(Progress::Interrupted(network(WRITE, &error))),
        };
        match response.status().as_u16() {
            200..=299 => Ok(Progress::Done),
            RESUME_INCOMPLETE => received(&response).map(Progress::Received),
            500..=599 => Ok(Progress::Interrupted(DriveError::Busy)),
            // The upload itself has expired, not the slot: the next sync starts a new one.
            status @ (404 | 410) => Err(DriveError::Status {
                operation: WRITE,
                status,
            }),
            _ => Err(refused(response, WRITE, slot.as_str())),
        }
    }
}

/// What writing a slot is called in errors.
const WRITE: &str = "write a slot";

/// How many bytes from the start Drive says it has, from a 308's `Range: bytes=0-N`; none
/// without one.
fn received(response: &Response<ureq::Body>) -> Result<usize, DriveError> {
    let Some(range) = response.headers().get("range") else {
        return Ok(0);
    };
    range
        .to_str()
        .ok()
        .and_then(|range| range.strip_prefix("bytes=0-"))
        .and_then(|last| last.parse::<usize>().ok())
        .and_then(|last| last.checked_add(1))
        .ok_or_else(|| invalid("Drive's account of an upload does not read"))
}

/// An HTTP client that reads every status itself, trusts Mozilla's roots through rustls with
/// `ring`, and gives up rather than hang.
fn agent() -> Agent {
    // `ring` lacks post-quantum key exchange, which rustls now marks deprecated. What crosses
    // here is already sealed under the ledger key with XChaCha20-Poly1305, which a recorded
    // session broken later would not open, and a short-lived access token; aws-lc-rs, the
    // provider that has it, is awkward to cross-compile for Android and iOS.
    #[allow(deprecated)]
    let crypto = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(crypto))
        .root_certs(RootCerts::WebPki)
        .build();
    Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(Some(CALL_TIMEOUT))
        .tls_config(tls)
        .build()
        .new_agent()
}

/// The response if Drive said yes, otherwise why not. `id` names the file in the error.
fn checked(
    response: Response<ureq::Body>,
    operation: &'static str,
    id: &str,
) -> Result<Response<ureq::Body>, DriveError> {
    if response.status().is_success() {
        return Ok(response);
    }
    Err(refused(response, operation, id))
}

/// Why Drive said no, from a response that is not a success.
fn refused(mut response: Response<ureq::Body>, operation: &'static str, id: &str) -> DriveError {
    let status = response.status().as_u16();
    // Read only to tell a rate limit from a refusal; a body that will not read is neither.
    let body = response
        .body_mut()
        .with_config()
        .limit(MOST_ERROR_BYTES)
        .read_to_string()
        .unwrap_or_default();
    refusal(status, &body, operation, id)
}

/// The 403 reasons that mean "fewer calls for a while". Drive's other `…LimitExceeded`
/// reasons — too many files in a folder, too many items made — do not pass by waiting, so they
/// are not here and read as a refusal.
const RATE_LIMITS: [&str; 4] = [
    "rateLimitExceeded",
    "userRateLimitExceeded",
    "dailyLimitExceeded",
    "sharingRateLimitExceeded",
];

/// What a status Drive answered with means. Drive says it is rate limiting with 429, or with
/// 403 and a reason naming the limit; a full Drive is a 403 too. Any other 403 is a refusal to
/// this sign-in.
fn refusal(status: u16, body: &str, operation: &'static str, id: &str) -> DriveError {
    let reasons = reasons(body);
    let says = |wanted: fn(&str) -> bool| reasons.iter().any(|reason| wanted(reason));
    match status {
        401 => DriveError::SignIn,
        429 => DriveError::Busy,
        403 if says(|reason| RATE_LIMITS.contains(&reason)) => DriveError::Busy,
        403 if says(|reason| reason == "storageQuotaExceeded") => DriveError::StorageFull,
        403 => DriveError::NoAccess { id: id.to_owned() },
        404 => DriveError::Missing { id: id.to_owned() },
        500..=599 => DriveError::Busy,
        _ => DriveError::Status { operation, status },
    }
}

/// The reasons in a Drive error body (`{"error":{"errors":[{"reason":…}]}}`); none for a body
/// that does not read so.
fn reasons(body: &str) -> Vec<String> {
    #[derive(Deserialize)]
    struct Body {
        error: Detail,
    }
    #[derive(Deserialize)]
    struct Detail {
        #[serde(default)]
        errors: Vec<Reason>,
    }
    #[derive(Deserialize)]
    struct Reason {
        #[serde(default)]
        reason: String,
    }
    serde_json::from_str::<Body>(body)
        .map(|body| {
            body.error
                .errors
                .into_iter()
                .map(|entry| entry.reason)
                .collect()
        })
        .unwrap_or_default()
}

fn network(operation: &'static str, error: &ureq::Error) -> DriveError {
    DriveError::Network {
        operation,
        reason: error.to_string(),
    }
}

fn invalid(reason: impl Into<String>) -> DriveError {
    DriveError::Invalid {
        reason: reason.into(),
    }
}

/// Refuses an id Drive would not give: the same rule invitations hold ids to, and never only
/// dots, which a URL path reads as "here" or "up one".
fn check_id(id: &str) -> Result<(), DriveError> {
    let is_only_dots = id.bytes().all(|byte| byte == b'.');
    if is_only_dots || id.len() > MAX_ID_BYTES || !id.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(invalid("Drive gave a file id that is not one"));
    }
    Ok(())
}

/// `id` as one segment of a URL path. Drive's ids are letters, digits, `-` and `_`; anything
/// else is percent-encoded, so an id can never reach another path or add a query.
fn path_segment(id: &str) -> Result<String, DriveError> {
    check_id(id)?;
    let mut segment = String::with_capacity(id.len());
    for byte in id.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            segment.push(char::from(byte));
        } else {
            segment.push_str(&format!("%{byte:02X}"));
        }
    }
    Ok(segment)
}

/// Refuses what cannot be an email address. Google decides whether it is an account.
fn check_email(email: &str) -> Result<(), DriveError> {
    let Some((local, domain)) = email.rsplit_once('@') else {
        return Err(invalid("that is not an email address"));
    };
    let is_plain = email.chars().all(|c| !c.is_whitespace() && !c.is_control());
    if local.is_empty() || domain.is_empty() || email.len() > MAX_EMAIL_BYTES || !is_plain {
        return Err(invalid("that is not an email address"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
