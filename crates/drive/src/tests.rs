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
                _ => {}
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let (status, reply) = answer(state, &method, &target, authorization, body);
        let head = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\n\r\n",
            reply.len()
        );
        if writer.write_all(head.as_bytes()).is_err() || writer.write_all(&reply).is_err() {
            return;
        }
    }
}

/// What Drive would answer, for the calls this crate makes.
fn answer(
    state: &Mutex<State>,
    method: &str,
    target: &str,
    authorization: Option<String>,
    body: Vec<u8>,
) -> (u16, Vec<u8>) {
    let mut state = state.lock().unwrap();
    state.sent.push(Sent {
        method: method.to_owned(),
        target: target.to_owned(),
        authorization,
        body: body.clone(),
    });
    if let Some((status, reply)) = state.answer.clone() {
        return (status, reply.into_bytes());
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let path: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (method, path.as_slice()) {
        ("POST", ["drive", "v3", "files"]) => {
            state.made += 1;
            let id = format!("file{}", state.made);
            let metadata: serde_json::Value = serde_json::from_slice(&body).unwrap();
            state.files.insert(id.clone(), (metadata, Vec::new()));
            (200, format!(r#"{{"id":"{id}"}}"#).into_bytes())
        }
        ("GET", ["drive", "v3", "files", id]) if query == "alt=media" => {
            if let Some(size) = state.oversized {
                return (200, vec![7; size]);
            }
            match state.files.get(*id) {
                Some((_, contents)) => (200, contents.clone()),
                None => (404, br#"{"error":{"code":404}}"#.to_vec()),
            }
        }
        ("PATCH", ["upload", "drive", "v3", "files", id]) => match state.files.get_mut(*id) {
            Some((_, contents)) => {
                *contents = body;
                (200, format!(r#"{{"id":"{id}"}}"#).into_bytes())
            }
            None => (404, br#"{"error":{"code":404}}"#.to_vec()),
        },
        ("POST", ["drive", "v3", "files", _, "permissions"]) => (200, b"{}".to_vec()),
        _ => (400, b"not a call this crate makes".to_vec()),
    }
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
