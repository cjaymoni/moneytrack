//! The shared ledger through the calls an app makes, as far as they go without reaching
//! Drive. What the calls do with Drive's answers is tested beside them, against a folder in
//! memory; what goes over the wire is `mt-drive`'s to test.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::Arc;

use mt_ffi::sharing::{ShareError, invitation_passphrase_words};
use mt_ffi::store::{Store, open_store};
use mt_sync::invite::{FolderId, Invitation};
use mt_sync::seal::LedgerKey;
use mt_sync::transport::SlotId;
use tempfile::TempDir;

/// Any access token: none of these calls gets as far as sending it.
const TOKEN: &str = "ya29.not-a-real-token";

async fn store_with(key: u8) -> (Arc<Store>, TempDir) {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");
    let store = open_store(path.to_string_lossy().into_owned(), vec![key; 32])
        .await
        .unwrap();
    (store, directory)
}

/// The code of a ledger with two slots, as a founding phone would show it.
fn code() -> String {
    let invitation = Invitation::new(
        FolderId::new("folder"),
        vec![SlotId::new("slot-1"), SlotId::new("slot-2")],
        LedgerKey::generate().unwrap(),
    )
    .unwrap();
    invitation.to_code().unwrap().as_str().to_owned()
}

#[tokio::test]
async fn a_new_ledger_is_in_no_shared_ledger_and_says_so() {
    let (phone, _directory) = store_with(1).await;

    assert_eq!(phone.shared_ledger().await, Ok(None));
    assert_eq!(phone.invitation_code().await, Err(ShareError::NotShared));
    assert_eq!(
        phone.sync_shared_ledger(TOKEN.to_owned()).await,
        Err(ShareError::NotShared)
    );
    assert_eq!(
        phone
            .share_shared_ledger(TOKEN.to_owned(), "friend@example.com".to_owned())
            .await,
        Err(ShareError::NotShared)
    );
    assert_eq!(phone.leave_shared_ledger().await, Ok(()));
}

#[tokio::test]
async fn a_scanned_code_joins_and_the_ledger_invites_onwards() {
    let (phone, _phone_directory) = store_with(1).await;
    let (tablet, _tablet_directory) = store_with(2).await;

    let joined = phone.join_shared_ledger(code()).await.unwrap();
    let onward = phone.invitation_code().await.unwrap();
    let tablet_joined = tablet.join_shared_ledger(onward).await.unwrap();

    assert_eq!(joined.folder, "folder");
    assert_eq!(joined.slots, 2);
    assert_eq!(
        joined.slot_ids,
        vec!["slot-1".to_owned(), "slot-2".to_owned()]
    );
    assert_eq!(joined.own_slot, None);
    assert_eq!(tablet_joined, joined);
    assert_eq!(phone.shared_ledger().await, Ok(Some(joined)));
}

#[tokio::test]
async fn a_sealed_invitation_joins_with_its_passphrase_and_not_without() {
    let (phone, _phone_directory) = store_with(1).await;
    let (tablet, _tablet_directory) = store_with(2).await;
    phone.join_shared_ledger(code()).await.unwrap();
    let sealed = phone.seal_invitation().await.unwrap();

    let misspelt = tablet
        .join_sealed_shared_ledger(sealed.sealed.clone(), "one two".to_owned())
        .await;
    let joined = tablet
        .join_sealed_shared_ledger(sealed.sealed, sealed.passphrase.clone())
        .await
        .unwrap();

    assert_eq!(
        sealed.passphrase.split(' ').count(),
        usize::try_from(invitation_passphrase_words()).unwrap()
    );
    assert!(matches!(misspelt, Err(ShareError::NotPassphrase { .. })));
    assert_eq!(joined.folder, "folder");
}

#[tokio::test]
async fn joining_twice_or_founding_while_joined_is_refused_without_reaching_drive() {
    let (phone, _directory) = store_with(1).await;
    phone.join_shared_ledger(code()).await.unwrap();

    assert_eq!(
        phone.join_shared_ledger(code()).await,
        Err(ShareError::AlreadyShared)
    );
    assert_eq!(
        phone.found_shared_ledger(TOKEN.to_owned()).await,
        Err(ShareError::AlreadyShared)
    );
}

#[tokio::test]
async fn an_empty_access_token_is_refused_before_anything_is_sent() {
    let (phone, _directory) = store_with(1).await;
    phone.join_shared_ledger(code()).await.unwrap();

    let refused = phone.sync_shared_ledger(String::new()).await;

    assert!(matches!(
        refused,
        Err(ShareError::Failed { ref operation, .. }) if operation == "reach Drive"
    ));
}

#[tokio::test]
async fn leaving_forgets_the_ledger() {
    let (phone, _directory) = store_with(1).await;
    phone.join_shared_ledger(code()).await.unwrap();

    phone.leave_shared_ledger().await.unwrap();

    assert_eq!(phone.shared_ledger().await, Ok(None));
    assert!(phone.join_shared_ledger(code()).await.is_ok());
}

#[tokio::test]
async fn a_code_that_is_not_an_invitation_is_refused() {
    let (phone, _directory) = store_with(1).await;

    let refused = phone.join_shared_ledger("hello".to_owned()).await;

    assert!(matches!(refused, Err(ShareError::NotInvitation { .. })));
    assert_eq!(phone.shared_ledger().await, Ok(None));
}
