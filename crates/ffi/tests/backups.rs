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
    let (restored_accounts, original_accounts) = (
        other.accounts().await.unwrap(),
        phone.accounts().await.unwrap(),
    );
    assert_eq!(restored_accounts.len(), original_accounts.len());
    for (restored_account, original) in restored_accounts.iter().zip(&original_accounts) {
        assert_eq!(restored_account.id, original.id);
        assert_eq!(restored_account.name, original.name);
        assert_eq!(restored_account.opening_balance, original.opening_balance);
        // Never sent from the first phone, so it goes out as this phone's write.
        assert_eq!(restored_account.sync.device_id, other.device_id());
    }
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

#[tokio::test]
async fn a_restore_the_person_agreed_to_restores_as_any_other() {
    let (phone, directory) = store_with(1).await;
    let account = phone.create_account(account_input(0)).await.unwrap();
    let backup = path_in(&directory, "moneytrack.backup");
    let written = phone
        .back_up(backup.clone(), PASSPHRASE.to_owned())
        .await
        .unwrap();
    let (other, _d) = store_with(2).await;

    let restored = other
        .restore_sharing_unsent(backup, PASSPHRASE.to_owned())
        .await
        .unwrap();

    assert_eq!(restored, written);
    let accounts = other.accounts().await.unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].id, account.id);
    assert_eq!(accounts[0].sync.device_id, other.device_id());
}

#[test]
fn a_restore_that_would_share_rows_crosses_with_how_many() {
    let crossed = StoreError::from(mt_store::StoreError::WouldShare { rows: 3 });

    assert_eq!(crossed, StoreError::WouldShare { rows: 3 });
    assert_eq!(
        crossed.to_string(),
        "restoring would send this shared ledger 3 rows its members may never have had"
    );
    assert_eq!(
        StoreError::from(mt_store::StoreError::WouldShare { rows: 1 }).to_string(),
        "restoring would send this shared ledger 1 row its members may never have had"
    );
}

#[test]
#[cfg(target_pointer_width = "64")]
fn a_count_too_large_for_the_boundary_saturates() {
    let crossed = StoreError::from(mt_store::StoreError::WouldShare { rows: usize::MAX });

    assert_eq!(crossed, StoreError::WouldShare { rows: u32::MAX });
}

#[test]
fn a_restore_the_screens_were_not_told_of_crosses_as_restored() {
    let crossed = StoreError::from(mt_store::StoreError::RestoredNotShown {
        reason: "the database lock is poisoned".to_owned(),
    });

    assert_eq!(
        crossed,
        StoreError::RestoredNotShown {
            reason: "the database lock is poisoned".to_owned()
        }
    );
}
