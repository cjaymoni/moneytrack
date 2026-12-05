//! Backing up and restoring, through the calls an app makes.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::sync::Arc;

use common::{account_input, transaction_input};
use mt_ffi::backups::{inspect_backup, min_passphrase_chars};
use mt_ffi::store::{Store, StoreError, open_store};
use tempfile::TempDir;

const PASSPHRASE: &str = "correct horse battery";

async fn store_with(key: u8) -> (Arc<Store>, TempDir) {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("ledger.db");
    let store = open_store(path.to_string_lossy().into_owned(), vec![key; 32])
        .await
        .unwrap();
    (store, directory)
}

fn path_in(directory: &TempDir, name: &str) -> String {
    directory.path().join(name).to_string_lossy().into_owned()
}

#[tokio::test]
async fn a_ledger_backs_up_and_restores_onto_another_phone() {
    let (phone, directory) = store_with(1).await;
    let account = phone.create_account(account_input(0)).await.unwrap();
    phone
        .record_transaction(transaction_input(&account.id, 250))
        .await
        .unwrap();
    let backup = path_in(&directory, "moneytrack.backup");

    let written = phone
        .back_up(backup.clone(), PASSPHRASE.to_owned())
        .await
        .unwrap();
    let inspected = inspect_backup(backup.clone(), PASSPHRASE.to_owned())
        .await
        .unwrap();
    let (other, _d) = store_with(2).await;
    let restored = other.restore(backup, PASSPHRASE.to_owned()).await.unwrap();

    assert_eq!((written.accounts, written.transactions), (1, 1));
    assert!(written.written_at.ends_with('Z'), "{}", written.written_at);
    assert_eq!(inspected, written);
    assert_eq!(restored, written);
    assert_eq!(
        other.accounts().await.unwrap(),
        phone.accounts().await.unwrap()
    );
    assert_ne!(other.device_id(), phone.device_id());
}

#[tokio::test]
async fn refusals_cross_as_errors_an_app_can_tell_apart() {
    let (phone, directory) = store_with(1).await;
    let backup = path_in(&directory, "moneytrack.backup");
    let short = "a".repeat(usize::try_from(min_passphrase_chars()).unwrap() - 1);

    let too_short = phone.back_up(backup.clone(), short).await.unwrap_err();
    phone
        .back_up(backup.clone(), PASSPHRASE.to_owned())
        .await
        .unwrap();
    let taken = phone
        .back_up(backup.clone(), PASSPHRASE.to_owned())
        .await
        .unwrap_err();
    let wrong = inspect_backup(backup.clone(), "wrong horse battery".to_owned())
        .await
        .unwrap_err();
    let missing = phone
        .restore(path_in(&directory, "nothing"), PASSPHRASE.to_owned())
        .await
        .unwrap_err();

    assert!(matches!(&too_short, StoreError::Invalid { entity, .. } if entity == "passphrase"));
    assert!(matches!(&taken, StoreError::Invalid { entity, .. } if entity == "backup"));
    assert_eq!(wrong, StoreError::Unreadable);
    assert!(matches!(&missing, StoreError::Invalid { entity, .. } if entity == "backup"));
}

#[test]
fn the_form_and_the_store_agree_on_the_shortest_passphrase() {
    assert_eq!(min_passphrase_chars(), 10);
}
