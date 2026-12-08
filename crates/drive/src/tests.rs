//! [`Drive`] against a stand-in for Drive on this machine: a small HTTP server answering the
//! calls this crate makes, keeping files in memory and every request it was sent.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use mt_core::ids::DeviceId;
use mt_sync::claim::claim_slot;
use mt_sync::seal::LedgerKey;
use uuid::Uuid;

use super::*;

const TOKEN: &str = "ya29.a-token-for-tests";

/// One request the stand-in was sent.
#[derive(Debug, Clone)]
struct Sent {
    method: String,
    target: String,
    authorization: Option<String>,
    /// Every header but the authorization, by lower-case name.
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

/// What the stand-in holds.
#[derive(Default)]
struct State {
    /// Files by id: their metadata and contents.
    files: BTreeMap<String, (serde_json::Value, Vec<u8>)>,
    made: usize,
    sent: Vec<Sent>,
    /// Answered to every request instead, while set.
    answer: Option<(u16, String)>,
    /// Answered to a read instead of the file, while set: bytes of this many.
    oversized: Option<usize>,
    /// Open resumable uploads by session: the file and what has arrived.
    uploads: BTreeMap<String, (String, Vec<u8>)>,
    /// Uploads whose last piece landed: asked about, Drive says they are done.
    finished: Vec<String>,
    /// How many questions about an upload to answer 503 to.
    questions_to_fail: usize,
    /// While set, every second question loses everything that had arrived, so Drive says it
    /// holds less than it said before, then the truth again once more is sent.
    forgets_every_other_question: bool,
    /// How many questions about uploads were asked, for [`State::forgets_every_other_question`].
    questions_asked: usize,
    /// While set, every piece or question past this many is refused with 400, so a write
    /// that would never give up fails instead of hanging the test.
    most_puts: Option<usize>,
    /// How many pieces and questions have arrived, for [`State::most_puts`].
    puts_taken: usize,
    /// How many pieces of an upload to answer 503 to before taking them, keeping nothing.
    pieces_to_fail: usize,
    /// While set, keeps only this much of each piece and asks for the rest.
    piece_kept: Option<usize>,
    /// How many pieces of an upload to take and then hang up on without answering.
    pieces_to_drop: usize,
    /// Answered as the `Range` of every "send more", instead of what arrived, while set.
    range_said: Option<String>,
    /// Answered as the upload address instead of the stand-in's own, while set.
    upload_address: Option<String>,
}

/// Drive, on this machine.
struct FakeDrive {
    state: Arc<Mutex<State>>,
    port: u16,
}

impl FakeDrive {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let serving = Arc::clone(&state);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let state = Arc::clone(&serving);
                std::thread::spawn(move || serve(stream, &state));
            }
        });
        Self { state, port }
    }

    fn drive(&self) -> Drive {
        Drive::at(
            TOKEN,
            &format!("http://127.0.0.1:{}/drive/v3", self.port),
            &format!("http://127.0.0.1:{}/upload/drive/v3", self.port),
        )
        .unwrap()
    }

    fn sent(&self) -> Vec<Sent> {
        self.state.lock().unwrap().sent.clone()
    }

    fn answer(&self, status: u16, body: &str) {
        self.state.lock().unwrap().answer = Some((status, body.to_owned()));
    }

    fn metadata(&self, id: &str) -> serde_json::Value {
        self.state.lock().unwrap().files[id].0.clone()
    }
}

/// Answers requests on one connection until it closes.
fn serve(stream: TcpStream, state: &Mutex<State>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut writer = stream;
    loop {
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
            return;
        }
        let mut parts = request_line.split_whitespace();
        let (method, target) = (
            parts.next().unwrap_or_default().to_owned(),
            parts.next().unwrap_or_default().to_owned(),
        );
        let mut length = 0;
        let mut authorization = None;
        let mut headers = BTreeMap::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse().unwrap(),
                "authorization" => authorization = Some(value.trim().to_owned()),
                other => {
                    headers.insert(other.to_owned(), value.trim().to_owned());
                }
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let request = Sent {
            method,
            target,
            authorization,
            headers,
            body,
        };
        let Reply {
            status,
            body: reply,
            headers: extra,
            is_dropped,
        } = answer(state, request);
        if is_dropped {
            return;
        }
        let extra: String = extra
            .iter()
            .map(|(name, value)| format!("{name}: {value}\r\n"))
            .collect();
        let head = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\n{extra}\r\n",
            reply.len()
        );
        if writer.write_all(head.as_bytes()).is_err() || writer.write_all(&reply).is_err() {
            return;
        }
    }
}

/// What the stand-in answers to one request.
struct Reply {
    status: u16,
    body: Vec<u8>,
    headers: Vec<(&'static str, String)>,
    /// Hang up instead of answering.
    is_dropped: bool,
}

impl Reply {
    fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            body: body.into(),
            headers: Vec::new(),
            is_dropped: false,
        }
    }

    fn with(mut self, name: &'static str, value: String) -> Self {
        self.headers.push((name, value));
        self
    }
}

/// What Drive would answer, for the calls this crate makes.
fn answer(state: &Mutex<State>, sent: Sent) -> Reply {
    let mut state = state.lock().unwrap();
    state.sent.push(sent.clone());
    if let Some((status, reply)) = state.answer.clone() {
        return Reply::new(status, reply);
    }
    let Sent {
        method,
        target,
        headers,
        body,
        ..
    } = sent;
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let path: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let missing = || Reply::new(404, br#"{"error":{"code":404}}"#.to_vec());
    match (method.as_str(), path.as_slice()) {
        ("POST", ["drive", "v3", "files"]) => {
            state.made += 1;
            let id = format!("file{}", state.made);
            let metadata: serde_json::Value = serde_json::from_slice(&body).unwrap();
            state.files.insert(id.clone(), (metadata, Vec::new()));
            Reply::new(200, format!(r#"{{"id":"{id}"}}"#))
        }
        ("GET", ["drive", "v3", "files", id]) if query == "alt=media" => {
            if let Some(size) = state.oversized {
                return Reply::new(200, vec![7; size]);
            }
            match state.files.get(*id) {
                Some((_, contents)) => Reply::new(200, contents.clone()),
                None => missing(),
            }
        }
        ("PATCH", ["upload", "drive", "v3", "files", id])
            if query.starts_with("uploadType=resumable") =>
        {
            if !state.files.contains_key(*id) {
                return missing();
            }
            let session = format!("s{}", state.uploads.len() + 1);
            state
                .uploads
                .insert(session.clone(), ((*id).to_owned(), Vec::new()));
            let port = headers["host"].rsplit(':').next().unwrap().to_owned();
            let address = state.upload_address.clone().unwrap_or(format!(
                "http://127.0.0.1:{port}/upload/drive/v3/files/{id}?uploadType=resumable&upload_id={session}"
            ));
            Reply::new(200, Vec::new()).with("Location", address)
        }
        ("PATCH", ["upload", "drive", "v3", "files", id]) => match state.files.get_mut(*id) {
            Some((_, contents)) => {
                *contents = body;
                Reply::new(200, format!(r#"{{"id":"{id}"}}"#))
            }
            None => missing(),
        },
        ("PUT", ["upload", "drive", "v3", "files", _]) => {
            let session = query.rsplit("upload_id=").next().unwrap().to_owned();
            take_piece(&mut state, &session, &headers["content-range"], body)
        }
        ("POST", ["drive", "v3", "files", _, "permissions"]) => Reply::new(200, b"{}".to_vec()),
        _ => Reply::new(400, b"not a call this crate makes".to_vec()),
    }
}

/// Takes one piece of a resumable upload, or answers how much has arrived, as Drive does.
fn take_piece(state: &mut State, session: &str, content_range: &str, body: Vec<u8>) -> Reply {
    let (range, total) = content_range
        .strip_prefix("bytes ")
        .unwrap()
        .split_once('/')
        .unwrap();
    let total: usize = total.parse().unwrap();
    let is_asking = range == "*";
    state.puts_taken += 1;
    if state.most_puts.is_some_and(|most| state.puts_taken > most) {
        return Reply::new(400, b"the write did not give up".to_vec());
    }
    if !is_asking && state.pieces_to_fail > 0 {
        state.pieces_to_fail -= 1;
        return Reply::new(503, b"{}".to_vec());
    }
    let kept = state.piece_kept;
    let range_said = state.range_said.clone();
    let is_dropped = !is_asking && state.pieces_to_drop > 0;
    if is_dropped {
        state.pieces_to_drop -= 1;
    }
    if is_asking && state.questions_to_fail > 0 {
        state.questions_to_fail -= 1;
        return Reply::new(503, b"{}".to_vec());
    }
    if is_asking && state.finished.iter().any(|done| done == session) {
        return Reply::new(200, br#"{"id":"done"}"#.to_vec());
    }
    if is_asking {
        state.questions_asked += 1;
    }
    let forgets = is_asking && state.forgets_every_other_question && state.questions_asked % 2 == 0;
    let Some((id, arrived)) = state.uploads.get_mut(session) else {
        return Reply::new(404, b"{}".to_vec());
    };
    if forgets {
        arrived.clear();
    }
    if !is_asking {
        let from: usize = range.split_once('-').unwrap().0.parse().unwrap();
        assert_eq!(from, arrived.len(), "a piece starts where the last ended");
        let keep = kept.unwrap_or(body.len()).min(body.len());
        arrived.extend_from_slice(&body[..keep]);
    }
    let mut reply = if arrived.len() < total {
        let reply = Reply::new(RESUME_INCOMPLETE, Vec::new());
        match (range_said, arrived.len()) {
            (Some(said), _) => reply.with("Range", said),
            (None, 0) => reply,
            (None, got) => reply.with("Range", format!("bytes=0-{}", got - 1)),
        }
    } else {
        let (id, contents) = (id.clone(), std::mem::take(arrived));
        state.files.get_mut(&id).unwrap().1 = contents;
        state.finished.push(session.to_owned());
        Reply::new(200, format!(r#"{{"id":"{id}"}}"#))
    };
    reply.is_dropped = is_dropped;
    reply
}

/// Bytes that tell their own positions apart, `len` of them.
fn patterned(len: usize) -> Vec<u8> {
    (0..len).map(|n| u8::try_from(n % 251).unwrap()).collect()
}

#[test]
fn a_new_ledgers_folder_holds_empty_slots_made_by_this_sign_in() {
    let fake = FakeDrive::start();
    let drive = fake.drive();

    let made = drive.make_folder(3).unwrap();

    assert_eq!(made.folder, FolderId::new("file1"));
    assert_eq!(
        made.slots,
        ["file2", "file3", "file4"].map(SlotId::new).to_vec()
    );
    assert_eq!(fake.metadata("file1")["mimeType"], FOLDER_MIME);
    assert_eq!(fake.metadata("file1")["name"], FOLDER_NAME);
    assert_eq!(fake.metadata("file3")["parents"][0], "file1");
    assert_eq!(fake.metadata("file3")["name"], "slot-2");
    for slot in &made.slots {
        assert_eq!(drive.read(slot).unwrap(), None, "a new slot is empty");
    }
    let bearer = format!("Bearer {TOKEN}");
    assert!(
        fake.sent()
            .iter()
            .all(|sent| sent.authorization.as_deref() == Some(bearer.as_str()))
    );
}

#[test]
fn a_slot_reads_back_what_was_written_and_a_write_replaces_it() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);

    drive.write(&slot, b"first log").unwrap();
    drive.write(&slot, &[0, 1, 2, 255]).unwrap();

    assert_eq!(drive.read(&slot).unwrap(), Some(vec![0, 1, 2, 255]));
    let upload = fake
        .sent()
        .into_iter()
        .find(|sent| sent.method == "PATCH")
        .unwrap();
    assert!(
        upload
            .target
            .starts_with("/upload/drive/v3/files/file2?uploadType=media")
    );
    assert_eq!(upload.body, b"first log");
}

#[test]
fn two_devices_claim_different_slots_of_one_folder() {
    let fake = FakeDrive::start();
    let made = fake.drive().make_folder(4).unwrap();
    let key = LedgerKey::generate().unwrap();
    let phone = DeviceId::from_uuid(Uuid::from_u128(1));
    let mac = DeviceId::from_uuid(Uuid::from_u128(2));

    let phones = claim_slot(&fake.drive(), &key, phone, &made.slots, || {}).unwrap();
    let macs = claim_slot(&fake.drive(), &key, mac, &made.slots, || {}).unwrap();
    let again = claim_slot(&fake.drive(), &key, phone, &made.slots, || {}).unwrap();

    assert_ne!(phones, macs);
    assert_eq!(again, phones, "a device finds the slot it claimed before");
}

#[test]
fn what_drive_answers_is_told_apart() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = SlotId::new("abc");
    let cases = [
        (401, "{}", DriveError::SignIn),
        (429, "{}", DriveError::Busy),
        (
            403,
            r#"{"error":{"errors":[{"reason":"userRateLimitExceeded"}]}}"#,
            DriveError::Busy,
        ),
        (
            403,
            r#"{"error":{"errors":[{"reason":"insufficientFilePermissions"}]}}"#,
            DriveError::NoAccess {
                id: "abc".to_owned(),
            },
        ),
        (
            403,
            r#"{"error":{"errors":[{"reason":"dailyLimitExceeded"}]}}"#,
            DriveError::Busy,
        ),
        (
            403,
            r#"{"error":{"errors":[{"reason":"sharingRateLimitExceeded"}]}}"#,
            DriveError::Busy,
        ),
        (
            403,
            r#"{"error":{"errors":[{"reason":"storageQuotaExceeded"}]}}"#,
            DriveError::StorageFull,
        ),
        (
            403,
            r#"{"error":{"errors":[{"reason":"appNotAuthorizedToFile"}]}}"#,
            DriveError::NoAccess {
                id: "abc".to_owned(),
            },
        ),
        (
            403,
            r#"{"error":{"errors":[{"reason":"activeItemCreationLimitExceeded"}]}}"#,
            DriveError::NoAccess {
                id: "abc".to_owned(),
            },
        ),
        (
            403,
            "not json",
            DriveError::NoAccess {
                id: "abc".to_owned(),
            },
        ),
        (
            404,
            "{}",
            DriveError::Missing {
                id: "abc".to_owned(),
            },
        ),
        (503, "{}", DriveError::Busy),
        (
            418,
            "{}",
            DriveError::Status {
                operation: "read a slot",
                status: 418,
            },
        ),
    ];
    for (status, body, expected) in cases {
        fake.answer(status, body);
        assert_eq!(drive.read(&slot).unwrap_err(), expected, "{status} {body}");
    }
    fake.answer(401, "{}");
    assert_eq!(drive.write(&slot, b"log").unwrap_err(), DriveError::SignIn);
}

#[test]
fn a_slot_larger_than_any_log_is_refused_unread() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    fake.state.lock().unwrap().oversized = Some(MAX_SLOT_BYTES + 1);

    assert_eq!(
        drive.read(&slot).unwrap_err(),
        DriveError::TooLarge {
            id: "file2".to_owned()
        }
    );
    fake.state.lock().unwrap().oversized = Some(MAX_SLOT_BYTES);
    assert_eq!(
        drive.read(&slot).unwrap().map(|bytes| bytes.len()),
        Some(MAX_SLOT_BYTES)
    );
}

#[test]
fn sharing_makes_the_other_person_a_writer_and_tells_them() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let folder = drive.make_folder(1).unwrap().folder;

    drive.share(&folder, "ama@example.com").unwrap();

    let shared = fake.sent().into_iter().last().unwrap();
    assert_eq!(shared.method, "POST");
    assert_eq!(
        shared.target,
        "/drive/v3/files/file1/permissions?sendNotificationEmail=true"
    );
    let permission: serde_json::Value = serde_json::from_slice(&shared.body).unwrap();
    assert_eq!(
        permission,
        serde_json::json!({ "role": "writer", "type": "user", "emailAddress": "ama@example.com" })
    );
}

#[test]
fn what_cannot_be_right_is_refused_before_anything_is_sent() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let folder = FolderId::new("folder");

    for email in [
        "",
        "ama",
        "@example.com",
        "ama@",
        "ama @example.com",
        "ama@ex\nample.com",
    ] {
        assert!(
            matches!(drive.share(&folder, email), Err(DriveError::Invalid { .. })),
            "{email:?}"
        );
    }
    let long = format!("{}@example.com", "a".repeat(MAX_EMAIL_BYTES));
    assert!(matches!(
        drive.share(&folder, &long),
        Err(DriveError::Invalid { .. })
    ));
    for slots in [0, MAX_SLOTS + 1] {
        assert!(matches!(
            drive.make_folder(slots),
            Err(DriveError::Invalid { .. })
        ));
    }
    for id in ["", "a b", "x\u{e9}"] {
        assert!(matches!(
            drive.read(&SlotId::new(id)),
            Err(DriveError::Invalid { .. })
        ));
    }
    assert!(fake.sent().is_empty());
}

#[test]
fn an_id_reaches_only_its_own_file() {
    assert_eq!(path_segment("1AbC-d_9").unwrap(), "1AbC-d_9");
    assert_eq!(path_segment("../x?y#z").unwrap(), "..%2Fx%3Fy%23z");
    for only_dots in [".", "..", "..."] {
        assert!(
            matches!(path_segment(only_dots), Err(DriveError::Invalid { .. })),
            "{only_dots}"
        );
    }
}

#[test]
fn a_large_slot_goes_up_in_pieces_and_reads_back_whole() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    let log = patterned(2 * UPLOAD_PIECE_BYTES + 5);

    drive.write(&slot, &log).unwrap();

    assert_eq!(drive.read(&slot).unwrap(), Some(log.clone()));
    let sent = fake.sent();
    let start = sent.iter().find(|sent| sent.method == "PATCH").unwrap();
    assert!(start.target.contains("uploadType=resumable"));
    assert_eq!(
        start.headers["x-upload-content-length"],
        log.len().to_string()
    );
    let pieces: Vec<&Sent> = sent.iter().filter(|sent| sent.method == "PUT").collect();
    let total = log.len();
    let last = UPLOAD_PIECE_BYTES * 2;
    assert_eq!(
        pieces
            .iter()
            .map(|piece| piece.headers["content-range"].clone())
            .collect::<Vec<_>>(),
        [
            format!("bytes 0-{}/{total}", UPLOAD_PIECE_BYTES - 1),
            format!("bytes {UPLOAD_PIECE_BYTES}-{}/{total}", last - 1),
            format!("bytes {last}-{}/{total}", total - 1),
        ]
    );
    let bearer = format!("Bearer {TOKEN}");
    assert!(
        pieces
            .iter()
            .all(|piece| piece.authorization.as_deref() == Some(bearer.as_str()))
    );
}

#[test]
fn a_slot_of_exactly_one_piece_goes_in_one_call() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);

    drive.write(&slot, &patterned(UPLOAD_PIECE_BYTES)).unwrap();

    let sent = fake.sent();
    assert!(sent.iter().all(|sent| sent.method != "PUT"));
    assert!(
        sent.iter()
            .any(|sent| sent.target.contains("uploadType=media"))
    );
}

#[test]
fn a_piece_cut_off_is_sent_again_from_where_drive_got_to() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    let log = patterned(UPLOAD_PIECE_BYTES + 1000);
    fake.state.lock().unwrap().pieces_to_fail = MOST_SETBACKS;

    drive.write(&slot, &log).unwrap();

    assert_eq!(drive.read(&slot).unwrap(), Some(log));
    let asked = fake
        .sent()
        .iter()
        .filter(|sent| {
            sent.method == "PUT" && sent.headers["content-range"].starts_with("bytes */")
        })
        .count();
    assert_eq!(asked, MOST_SETBACKS, "each setback asks how far it got");
}

#[test]
fn drive_keeping_only_part_of_each_piece_still_ends_with_the_whole_slot() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    let log = patterned(UPLOAD_PIECE_BYTES + 1000);
    fake.state.lock().unwrap().piece_kept = Some(UPLOAD_PIECE_BYTES - 256 * 1024);

    drive.write(&slot, &log).unwrap();

    assert_eq!(drive.read(&slot).unwrap(), Some(log));
}

/// How many times the stand-in was asked how much of an upload arrived.
fn times_asked(fake: &FakeDrive) -> usize {
    fake.sent()
        .iter()
        .filter(|sent| {
            sent.method == "PUT" && sent.headers["content-range"].starts_with("bytes */")
        })
        .count()
}

/// How many pieces and questions the stand-in was sent.
fn puts(fake: &FakeDrive) -> usize {
    fake.sent()
        .iter()
        .filter(|sent| sent.method == "PUT")
        .count()
}

#[test]
fn a_connection_lost_after_a_piece_arrived_goes_on_from_where_drive_got_to() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    let log = patterned(2 * UPLOAD_PIECE_BYTES + 7);
    fake.state.lock().unwrap().pieces_to_drop = 1;

    drive.write(&slot, &log).unwrap();

    assert_eq!(drive.read(&slot).unwrap(), Some(log));
    assert_eq!(times_asked(&fake), 1);
    let pieces = fake
        .sent()
        .iter()
        .filter(|sent| sent.method == "PUT")
        .count();
    assert_eq!(
        pieces, 4,
        "three pieces and one question, nothing sent twice"
    );
}

#[test]
fn a_connection_lost_after_the_last_piece_landed_needs_nothing_sent_again() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    let log = patterned(UPLOAD_PIECE_BYTES + 7);
    fake.state.lock().unwrap().pieces_to_drop = 2;

    drive.write(&slot, &log).unwrap();

    assert_eq!(drive.read(&slot).unwrap(), Some(log));
    assert_eq!(times_asked(&fake), 2);
    assert_eq!(
        puts(&fake),
        4,
        "two pieces, each followed by a question; the second answered done"
    );
}

#[test]
fn drive_taking_nothing_ends_the_write_rather_than_sending_forever() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    fake.state.lock().unwrap().piece_kept = Some(0);

    let failed = drive.write(&slot, &patterned(UPLOAD_PIECE_BYTES + 1));

    assert_eq!(
        failed.unwrap_err(),
        DriveError::Status {
            operation: "write a slot",
            status: RESUME_INCOMPLETE,
        }
    );
    let pieces = fake
        .sent()
        .iter()
        .filter(|sent| sent.method == "PUT")
        .count();
    assert_eq!(pieces, MOST_SETBACKS + 1);
}

#[test]
fn setbacks_recovered_from_do_not_add_up_to_giving_up() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    let pieces = MOST_SETBACKS + 1;
    let log = patterned(pieces * UPLOAD_PIECE_BYTES);
    // Every piece is cut off once after it lands: more setbacks than the limit in all, but
    // each followed by headway.
    fake.state.lock().unwrap().pieces_to_drop = pieces;

    drive.write(&slot, &log).unwrap();

    assert_eq!(drive.read(&slot).unwrap(), Some(log));
    assert_eq!(
        puts(&fake),
        2 * pieces,
        "each piece once, each followed by a question"
    );
}

#[test]
fn cut_off_pieces_that_drive_kept_nothing_of_end_the_write() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    {
        let mut state = fake.state.lock().unwrap();
        state.pieces_to_drop = usize::MAX;
        state.piece_kept = Some(0);
    }

    let failed = drive.write(&slot, &patterned(UPLOAD_PIECE_BYTES + 1));

    assert!(matches!(failed, Err(DriveError::Network { .. })));
    // Each cut-off piece is a setback; the answer to asking after it is not a second one.
    assert_eq!(puts(&fake), 2 * MOST_SETBACKS + 1);
}

#[test]
fn a_question_that_fails_is_asked_again_and_counts_as_a_setback() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    let log = patterned(UPLOAD_PIECE_BYTES + 1);
    {
        let mut state = fake.state.lock().unwrap();
        state.pieces_to_drop = 1;
        state.questions_to_fail = 1;
    }

    drive.write(&slot, &log).unwrap();
    assert_eq!(drive.read(&slot).unwrap(), Some(log));

    let failing = FakeDrive::start();
    let drive = failing.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    {
        let mut state = failing.state.lock().unwrap();
        state.pieces_to_drop = 1;
        state.questions_to_fail = usize::MAX;
    }
    let failed = drive.write(&slot, &patterned(UPLOAD_PIECE_BYTES + 1));
    assert_eq!(failed.unwrap_err(), DriveError::Busy);
    assert_eq!(
        puts(&failing),
        1 + MOST_SETBACKS,
        "one piece, then questions"
    );
}

#[test]
fn a_drive_that_says_it_holds_less_than_before_cannot_keep_the_write_going() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    {
        let mut state = fake.state.lock().unwrap();
        state.pieces_to_drop = usize::MAX;
        state.forgets_every_other_question = true;
        // Without the guard this write never ends; fail it with a reason instead of hanging.
        state.most_puts = Some(100);
    }

    // Every piece is cut off. Asked after the first, Drive has it; asked after the second, it
    // has nothing. Counting the first piece as headway each time round would never end.
    let failed = drive.write(&slot, &patterned(2 * UPLOAD_PIECE_BYTES + 7));

    assert!(
        matches!(failed, Err(DriveError::Network { .. })),
        "{failed:?}"
    );
    // p0 cut off (1); asked: has p0, past the most said, so the count restarts (0);
    // p1 cut off (1); asked: nothing (an answer to asking, uncounted); p0 cut off (2);
    // asked: has p0 again, no further than said before, so no restart; p1 cut off (3);
    // asked: nothing; p0 cut off (4): given up.
    assert_eq!(puts(&fake), 2 * (MOST_SETBACKS + 1) + 1);
}

#[test]
fn an_account_of_an_upload_that_cannot_be_right_is_refused() {
    for said in ["garbage", "bytes=5-9", "bytes=0-x", "bytes=0-999999999"] {
        let fake = FakeDrive::start();
        let drive = fake.drive();
        let slot = drive.make_folder(1).unwrap().slots.remove(0);
        fake.state.lock().unwrap().range_said = Some(said.to_owned());

        let failed = drive.write(&slot, &patterned(UPLOAD_PIECE_BYTES + 1));

        assert!(matches!(failed, Err(DriveError::Invalid { .. })), "{said}");
    }
}

#[test]
fn an_upload_that_keeps_failing_gives_up_and_leaves_the_slot_as_it_was() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    drive.write(&slot, b"the old log").unwrap();
    fake.state.lock().unwrap().pieces_to_fail = MOST_SETBACKS + 1;

    let failed = drive.write(&slot, &patterned(UPLOAD_PIECE_BYTES + 1));

    assert_eq!(failed.unwrap_err(), DriveError::Busy);
    assert_eq!(drive.read(&slot).unwrap(), Some(b"the old log".to_vec()));
}

#[test]
fn an_expired_upload_is_not_read_as_a_missing_slot() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    let port = fake.port;
    fake.state.lock().unwrap().upload_address = Some(format!(
        "http://127.0.0.1:{port}/upload/drive/v3/files/file2?uploadType=resumable&upload_id=gone"
    ));

    let failed = drive.write(&slot, &patterned(UPLOAD_PIECE_BYTES + 1));

    assert_eq!(
        failed.unwrap_err(),
        DriveError::Status {
            operation: "write a slot",
            status: 404,
        }
    );
}

#[test]
fn an_upload_address_off_drive_is_refused_before_any_piece_is_sent() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    let slot = drive.make_folder(1).unwrap().slots.remove(0);
    fake.state.lock().unwrap().upload_address =
        Some("https://elsewhere.example/upload?upload_id=s1".to_owned());

    let failed = drive.write(&slot, &patterned(UPLOAD_PIECE_BYTES + 1));

    assert!(matches!(failed, Err(DriveError::Invalid { .. })));
    assert!(fake.sent().iter().all(|sent| sent.method != "PUT"));
}

#[test]
fn a_reply_without_a_usable_id_is_refused() {
    let fake = FakeDrive::start();
    let drive = fake.drive();

    fake.answer(200, "<html>a captive portal</html>");
    assert!(matches!(
        drive.make_folder(1),
        Err(DriveError::Invalid { .. })
    ));
    fake.answer(200, r#"{"id":"has a space"}"#);
    assert!(matches!(
        drive.make_folder(1),
        Err(DriveError::Invalid { .. })
    ));
}

#[test]
fn the_token_is_never_printed_and_an_empty_one_is_refused() {
    let fake = FakeDrive::start();
    let drive = fake.drive();
    fake.answer(401, "{}");

    let refused = drive.read(&SlotId::new("abc")).unwrap_err();

    assert!(!format!("{drive:?}").contains(TOKEN));
    assert!(!refused.to_string().contains(TOKEN));
    assert!(matches!(Drive::new(""), Err(DriveError::Invalid { .. })));
    assert!(matches!(
        Drive::new("a token"),
        Err(DriveError::Invalid { .. })
    ));
    assert!(Drive::new(TOKEN).is_ok());
}

#[test]
fn drive_out_of_reach_says_so() {
    // A port nothing listens on: bound, then let go.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let drive = Drive::at(
        TOKEN,
        &format!("http://127.0.0.1:{port}/drive/v3"),
        &format!("http://127.0.0.1:{port}/upload/drive/v3"),
    )
    .unwrap();

    assert!(matches!(
        drive.read(&SlotId::new("abc")),
        Err(DriveError::Network {
            operation: "read a slot",
            ..
        })
    ));
}
