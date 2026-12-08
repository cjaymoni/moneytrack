//! The shared ledger's calls against a folder in memory standing in for Drive. What goes over
//! the wire to Drive is `mt-drive`'s to test; this is what the calls do with what it answers.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use mt_core::enums::AccountKind;
use mt_core::money::{Currency, Money};
use mt_store::NewAccount;
use tempfile::TempDir;

use super::*;

/// The shared folder, in memory. Can be made to fail every call as Drive would.
#[derive(Default)]
struct Folder {
    files: RefCell<BTreeMap<SlotId, Vec<u8>>>,
    folders_made: Cell<usize>,
    failing: RefCell<Option<DriveError>>,
    shared_with: RefCell<Vec<(FolderId, String)>>,
}

impl Folder {
    fn fail_with(&self, error: DriveError) {
        *self.failing.borrow_mut() = Some(error);
    }

    fn recover(&self) {
        *self.failing.borrow_mut() = None;
    }

    fn refusal(&self) -> Result<(), DriveError> {
        self.failing.borrow().clone().map_or(Ok(()), Err)
    }

    fn put(&self, slot: &str, bytes: &[u8]) {
        self.files
            .borrow_mut()
            .insert(SlotId::new(slot), bytes.to_vec());
    }
}

impl Slots for Folder {
    type Error = DriveError;

    fn read(&self, slot: &SlotId) -> Result<Option<Vec<u8>>, DriveError> {
        self.refusal()?;
        Ok(self.files.borrow().get(slot).cloned())
    }

    fn write(&self, slot: &SlotId, bytes: &[u8]) -> Result<(), DriveError> {
        self.refusal()?;
        self.files.borrow_mut().insert(slot.clone(), bytes.to_vec());
        Ok(())
    }
}

impl Host for Folder {
    fn make_folder(&self, slots: usize) -> Result<NewFolder, DriveError> {
        self.refusal()?;
        let n = self.folders_made.get() + 1;
        self.folders_made.set(n);
        Ok(NewFolder {
            folder: FolderId::new(format!("folder-{n}")),
            slots: (1..=slots)
                .map(|slot| SlotId::new(format!("folder-{n}-slot-{slot}")))
                .collect(),
        })
    }

    fn share(&self, folder: &FolderId, email: &str) -> Result<(), DriveError> {
        self.refusal()?;
        self.shared_with
            .borrow_mut()
            .push((folder.clone(), email.to_owned()));
        Ok(())
    }
}

/// One installation, with its own device id.
struct Device {
    store: DeviceStore,
    _directory: TempDir,
}

fn device() -> Device {
    let directory = TempDir::new().unwrap();
    let store = DeviceStore::open(&directory.path().join("ledger.db"), &[7; 32]).unwrap();
    Device {
        store,
        _directory: directory,
    }
}

fn open_wallet(store: &DeviceStore, name: &str) {
    let ghs = Currency::parse("GHS").unwrap();
    store
        .create_account(&NewAccount {
            name: name.to_owned(),
            kind: AccountKind::Momo,
            currency: ghs,
            opening_balance: Money::new(10_000, ghs),
        })
        .unwrap();
}

fn account_names(store: &DeviceStore) -> Vec<String> {
    let mut names: Vec<String> = store
        .accounts()
        .unwrap()
        .into_iter()
        .map(|account| account.name)
        .collect();
    names.sort();
    names
}

/// Waits out a claim without waiting, counting how many there were.
fn counted(settles: &Cell<usize>) -> impl FnMut() + '_ {
    || settles.set(settles.get() + 1)
}

fn no_wait() {}

/// The invitation `store` would hand another device, read back as that device would.
fn invitation_of(store: &DeviceStore) -> Invitation {
    let code = in_ledger(store).unwrap().invitation.to_code().unwrap();
    Invitation::from_code(&code).unwrap()
}

/// A shared ledger with one slot, joined by `store`.
fn join_one_slot(store: &DeviceStore) {
    let invitation = Invitation::new(
        FolderId::new("small"),
        vec![SlotId::new("only")],
        LedgerKey::generate().unwrap(),
    )
    .unwrap();
    join(store, &invitation).unwrap();
}

#[test]
fn founding_makes_a_folder_and_joins_it() {
    let phone = device();
    let folder = Folder::default();

    let founded = found(&phone.store, &folder).unwrap();

    assert_eq!(folder.folders_made.get(), 1);
    assert_eq!(founded.folder, "folder-1");
    assert_eq!(founded.slots, count(DEFAULT_SLOT_COUNT));
    assert_eq!(founded.own_slot, None);
    assert_eq!(described(&phone.store).unwrap(), Some(founded));
}

#[test]
fn founding_or_joining_again_is_refused_before_drive_is_touched() {
    let phone = device();
    let folder = Folder::default();
    found(&phone.store, &folder).unwrap();
    let invitation = invitation_of(&phone.store);

    assert_eq!(found(&phone.store, &folder), Err(ShareError::AlreadyShared));
    assert_eq!(
        join(&phone.store, &invitation),
        Err(ShareError::AlreadyShared)
    );
    assert_eq!(folder.folders_made.get(), 1);
}

#[test]
fn a_device_that_joins_receives_the_founders_ledger_and_sends_its_own() {
    let phone = device();
    let tablet = device();
    let folder = Folder::default();
    let settles = Cell::new(0);
    found(&phone.store, &folder).unwrap();
    open_wallet(&phone.store, "Phone wallet");

    let phone_first = sync(&phone.store, &folder, counted(&settles)).unwrap();
    join(&tablet.store, &invitation_of(&phone.store)).unwrap();
    open_wallet(&tablet.store, "Tablet wallet");
    let tablet_first = sync(&tablet.store, &folder, counted(&settles)).unwrap();
    let phone_second = sync(&phone.store, &folder, counted(&settles)).unwrap();

    assert_eq!(phone_first.pushed, 1);
    assert!(phone_first.restarted);
    assert_eq!(phone_first.blocked, None);
    assert_eq!(tablet_first.received, 1);
    assert_eq!(tablet_first.pushed, 1);
    assert_eq!(phone_second.received, 1);
    assert_eq!(phone_second.pushed, 0);
    assert!(!phone_second.restarted);
    let both = vec!["Phone wallet".to_owned(), "Tablet wallet".to_owned()];
    assert_eq!(account_names(&phone.store), both);
    assert_eq!(account_names(&tablet.store), both);
    // One claim each, waited out once; the phone's second sync claims nothing.
    assert_eq!(settles.get(), 2);
    let phone_slot = described(&phone.store).unwrap().unwrap().own_slot;
    let tablet_slot = described(&tablet.store).unwrap().unwrap().own_slot;
    assert!(phone_slot.is_some() && tablet_slot.is_some());
    assert_ne!(phone_slot, tablet_slot);
}

#[test]
fn a_sealed_invitation_opens_with_its_passphrase_typed_loosely() {
    let phone = device();
    let tablet = device();
    found(&phone.store, &Folder::default()).unwrap();
    let sealed = in_ledger(&phone.store).unwrap().invitation.seal().unwrap();
    let typed = format!("  {}  ", sealed.passphrase.as_str().to_uppercase());

    let invitation = Invitation::open(&sealed.bytes, &typed).unwrap();
    let joined = join(&tablet.store, &invitation).unwrap();

    assert_eq!(Some(joined), described(&phone.store).unwrap());
}

#[test]
fn a_sealed_invitation_refuses_another_passphrase_and_words_off_the_list() {
    let phone = device();
    found(&phone.store, &Folder::default()).unwrap();
    let invitation = in_ledger(&phone.store).unwrap().invitation;
    let sealed = invitation.seal().unwrap();
    let other = invitation.seal().unwrap();

    let wrong = Invitation::open(&sealed.bytes, other.passphrase.as_str()).map(|_| ());
    let misspelt =
        Invitation::open(&sealed.bytes, "correkt horse battery staple ab cd").map(|_| ());
    let short = Invitation::open(&sealed.bytes, "abacus").map(|_| ());

    assert_eq!(
        wrong.map_err(ShareError::from),
        Err(ShareError::WrongPassphrase)
    );
    assert_eq!(
        misspelt.map_err(ShareError::from),
        Err(ShareError::NotPassphrase {
            problem: PassphraseProblem::Unknown { position: 1 }
        })
    );
    assert_eq!(
        short.map_err(ShareError::from),
        Err(ShareError::NotPassphrase {
            problem: PassphraseProblem::Count {
                words: 1,
                expected: invitation_passphrase_words(),
            }
        })
    );
}

#[test]
fn a_code_that_is_not_an_invitation_is_refused() {
    let refused = Invitation::from_code("not an invitation").map(|_| ());

    assert!(matches!(
        refused.map_err(ShareError::from),
        Err(ShareError::NotInvitation { .. })
    ));
}

#[test]
fn calls_that_need_a_shared_ledger_say_there_is_none() {
    let phone = device();
    let folder = Folder::default();

    assert_eq!(described(&phone.store), Ok(None));
    assert_eq!(
        sync(&phone.store, &folder, no_wait).map(|_| ()),
        Err(ShareError::NotShared)
    );
    assert_eq!(
        share(&phone.store, &folder, "friend@example.com"),
        Err(ShareError::NotShared)
    );
    assert_eq!(
        in_ledger(&phone.store).map(|_| ()),
        Err(ShareError::NotShared)
    );
}

#[test]
fn an_expired_sign_in_reaches_the_app_as_such_from_a_claim_and_from_a_sync() {
    let phone = device();
    let folder = Folder::default();
    found(&phone.store, &folder).unwrap();

    folder.fail_with(DriveError::SignIn);
    let claiming = sync(&phone.store, &folder, no_wait).map(|_| ());
    folder.recover();
    sync(&phone.store, &folder, no_wait).unwrap();
    folder.fail_with(DriveError::Busy);
    let syncing = sync(&phone.store, &folder, no_wait).map(|_| ());

    assert_eq!(claiming, Err(ShareError::SignIn));
    assert_eq!(syncing, Err(ShareError::Busy));
}

#[test]
fn a_device_whose_slot_another_has_taken_moves_and_sends_everything_again() {
    let phone = device();
    let tablet = device();
    let folder = Folder::default();
    found(&phone.store, &folder).unwrap();
    sync(&phone.store, &folder, no_wait).unwrap();
    let phone_slot = described(&phone.store).unwrap().unwrap().own_slot.unwrap();
    join(&tablet.store, &invitation_of(&phone.store)).unwrap();
    open_wallet(&tablet.store, "Tablet wallet");
    // As a tablet restored from the phone's backup would: it believes the phone's slot is
    // its own.
    tablet
        .store
        .set_own_slot(&SlotId::new(&phone_slot))
        .unwrap();

    let report = sync(&tablet.store, &folder, no_wait).unwrap();
    sync(&phone.store, &folder, no_wait).unwrap();

    let tablet_slot = described(&tablet.store).unwrap().unwrap().own_slot.unwrap();
    assert_ne!(tablet_slot, phone_slot);
    assert_eq!(report.blocked, None);
    assert!(report.restarted);
    assert_eq!(report.pushed, 1);
    assert_eq!(
        account_names(&phone.store),
        vec!["Tablet wallet".to_owned()]
    );
}

#[test]
fn a_device_whose_slot_was_taken_with_no_other_free_reports_it() {
    let phone = device();
    let tablet = device();
    let folder = Folder::default();
    join_one_slot(&phone.store);
    open_wallet(&phone.store, "Phone wallet");
    sync(&phone.store, &folder, no_wait).unwrap();
    join(&tablet.store, &invitation_of(&phone.store)).unwrap();
    tablet.store.set_own_slot(&SlotId::new("only")).unwrap();

    let report = sync(&tablet.store, &folder, no_wait).unwrap();

    assert_eq!(
        report.blocked,
        Some(PushBlocked::SlotTaken {
            slot: "only".to_owned()
        })
    );
    assert_eq!(report.pushed, 0);
    assert_eq!(
        described(&tablet.store)
            .unwrap()
            .unwrap()
            .own_slot
            .as_deref(),
        Some("only")
    );
}

#[test]
fn a_device_holding_another_ledgers_key_claims_nothing() {
    let phone = device();
    let tablet = device();
    let folder = Folder::default();
    found(&phone.store, &folder).unwrap();
    sync(&phone.store, &folder, no_wait).unwrap();
    let phone_ledger = in_ledger(&phone.store).unwrap().invitation;
    let forged = Invitation::new(
        phone_ledger.folder().clone(),
        phone_ledger.slots().to_vec(),
        LedgerKey::generate().unwrap(),
    )
    .unwrap();
    join(&tablet.store, &forged).unwrap();

    let refused = sync(&tablet.store, &folder, no_wait).map(|_| ());

    assert!(matches!(refused, Err(ShareError::WrongKey { .. })));
    assert_eq!(described(&tablet.store).unwrap().unwrap().own_slot, None);
}

#[test]
fn a_device_joining_a_full_ledger_is_told_so() {
    let phone = device();
    let tablet = device();
    let folder = Folder::default();
    join_one_slot(&phone.store);
    sync(&phone.store, &folder, no_wait).unwrap();
    join(&tablet.store, &invitation_of(&phone.store)).unwrap();

    let refused = sync(&tablet.store, &folder, no_wait).map(|_| ());

    assert_eq!(refused, Err(ShareError::Full));
    assert_eq!(described(&tablet.store).unwrap().unwrap().own_slot, None);
}

#[test]
fn a_slot_holding_something_else_is_reported_and_the_rest_goes_through() {
    let phone = device();
    let folder = Folder::default();
    found(&phone.store, &folder).unwrap();
    sync(&phone.store, &folder, no_wait).unwrap();
    folder.put("folder-1-slot-5", b"not a log");
    open_wallet(&phone.store, "Phone wallet");

    let report = sync(&phone.store, &folder, no_wait).unwrap();

    assert_eq!(report.pushed, 1);
    assert_eq!(report.stalls.len(), 1);
    assert!(matches!(
        &report.stalls[0],
        SyncStall::Forged { slot } | SyncStall::Unreadable { slot, .. }
            if slot == "folder-1-slot-5"
    ));
}

#[test]
fn leaving_forgets_the_ledger_and_a_sync_then_has_none() {
    let phone = device();
    let folder = Folder::default();
    found(&phone.store, &folder).unwrap();
    sync(&phone.store, &folder, no_wait).unwrap();

    phone.store.leave_shared_ledger().unwrap();

    assert_eq!(described(&phone.store), Ok(None));
    assert_eq!(
        sync(&phone.store, &folder, no_wait).map(|_| ()),
        Err(ShareError::NotShared)
    );
    // And it can found or join another.
    assert_eq!(found(&phone.store, &folder).unwrap().folder, "folder-2");
}

#[test]
fn sharing_hands_the_folder_and_the_address_to_drive() {
    let phone = device();
    let folder = Folder::default();
    found(&phone.store, &folder).unwrap();

    share(&phone.store, &folder, "friend@example.com").unwrap();
    folder.fail_with(DriveError::NoAccess {
        id: "folder-1".to_owned(),
    });
    let refused = share(&phone.store, &folder, "friend@example.com");

    assert_eq!(
        *folder.shared_with.borrow(),
        vec![(FolderId::new("folder-1"), "friend@example.com".to_owned())]
    );
    assert_eq!(
        refused,
        Err(ShareError::NoAccess {
            id: "folder-1".to_owned()
        })
    );
}

#[test]
fn every_drive_failure_reaches_the_app_as_its_own_case() {
    let cases = [
        (DriveError::SignIn, ShareError::SignIn),
        (
            DriveError::NoAccess { id: "a".into() },
            ShareError::NoAccess { id: "a".into() },
        ),
        (
            DriveError::Missing { id: "b".into() },
            ShareError::Missing { id: "b".into() },
        ),
        (DriveError::Busy, ShareError::Busy),
        (DriveError::StorageFull, ShareError::DriveFull),
        (
            DriveError::TooLarge { id: "c".into() },
            ShareError::SlotTooLarge { id: "c".into() },
        ),
        (
            DriveError::Status {
                operation: "read a slot",
                status: 418,
            },
            ShareError::Drive {
                operation: "read a slot".into(),
                status: 418,
            },
        ),
        (
            DriveError::Network {
                operation: "read a slot",
                reason: "no route".into(),
            },
            ShareError::Offline {
                operation: "read a slot".into(),
                reason: "no route".into(),
            },
        ),
        (
            DriveError::Invalid {
                reason: "bad id".into(),
            },
            ShareError::Failed {
                operation: "reach Drive".into(),
                reason: "bad id".into(),
            },
        ),
    ];
    for (drive, expected) in cases {
        assert_eq!(ShareError::from(drive), expected);
    }
}

#[test]
fn a_passphrase_problem_reads_as_a_sentence() {
    let unknown = ShareError::NotPassphrase {
        problem: PassphraseProblem::Unknown { position: 3 },
    };
    let count = ShareError::NotPassphrase {
        problem: PassphraseProblem::Count {
            words: 4,
            expected: 6,
        },
    };

    assert_eq!(unknown.to_string(), "word 3 is not one the app uses");
    assert_eq!(
        count.to_string(),
        "a passphrase is 6 words, and 4 were typed"
    );
}

/// The app's handle over a fresh ledger that has joined a shared one.
fn joined_handle() -> (std::sync::Arc<Store>, TempDir) {
    let directory = TempDir::new().unwrap();
    let device = DeviceStore::open(&directory.path().join("ledger.db"), &[7; 32]).unwrap();
    join_one_slot(&device);
    (
        std::sync::Arc::new(Store::over(std::sync::Arc::new(device))),
        directory,
    )
}

// Holding the lock across the await is the point: it stands in for a sync that is running.
#[allow(clippy::await_holding_lock)]
#[tokio::test]
async fn a_leave_waits_for_whatever_holds_the_shared_ledger() {
    let (store, _directory) = joined_handle();
    let lock = store.sharing_lock();
    let held = lock.lock().unwrap();

    let leaving = tokio::spawn({
        let store = std::sync::Arc::clone(&store);
        async move { store.leave_shared_ledger().await }
    });
    tokio::task::yield_now().await;
    std::thread::sleep(Duration::from_millis(200));
    let left_while_held = leaving.is_finished();
    let still_shared = described(&store.device()).unwrap().is_some();
    drop(held);
    leaving.await.unwrap().unwrap();

    assert!(!left_while_held);
    assert!(still_shared);
    assert_eq!(described(&store.device()), Ok(None));
}

#[tokio::test]
async fn a_call_that_failed_holding_the_lock_does_not_stop_the_next() {
    let (store, _directory) = joined_handle();
    let lock = store.sharing_lock();
    let panicked = std::thread::spawn(move || {
        let _held = lock.lock().unwrap();
        panic!("a sync failed part way");
    })
    .join();

    store.leave_shared_ledger().await.unwrap();

    assert!(panicked.is_err());
    assert_eq!(described(&store.device()), Ok(None));
}

#[test]
fn a_sealed_invitation_never_prints_its_passphrase() {
    let sealed = SealedInvitationDto {
        sealed: vec![1, 2, 3],
        passphrase: "abacus abdomen abide".to_owned(),
    };

    let printed = format!("{sealed:?}");

    assert!(!printed.contains("abacus"), "{printed}");
    assert!(printed.contains("3 bytes"), "{printed}");
}
