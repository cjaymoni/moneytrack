//! A count sets the balance: each adjustment's amount is the gap to what was counted.

#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::{GHS, USD, account, days_after, transaction, tx_in};
use mt_core::enums::{Direction, TxSource, TxStatus};
use mt_core::ids::TxId;
use mt_core::ledger::{BalanceBasis, LedgerError, Settled, settle_counts, walk};
use mt_core::model::{Account, MAX_AMOUNT_MINOR, Transaction, ValidationError};
use mt_core::money::Money;
use time::OffsetDateTime;
use uuid::Uuid;

fn wallet(opening_minor: i64) -> Account {
    Account {
        opening_balance: Money::new(opening_minor, GHS),
        ..account()
    }
}

/// A count of `counted_minor` at `booked_at`, still saying the gap `stored` (signed) it was
/// written with.
fn count(
    account: &Account,
    counted_minor: i64,
    stored: i64,
    booked_at: OffsetDateTime,
) -> Transaction {
    let direction = if stored < 0 {
        Direction::Out
    } else {
        Direction::In
    };
    Transaction {
        source: TxSource::Adjustment,
        counted: Some(Money::new(counted_minor, GHS)),
        ..tx_in(account.id, direction, stored.abs(), booked_at)
    }
}

/// The rows with each settled adjustment's new amount written in, as a store would.
fn applied(rows: &[Transaction], settled: &[Settled]) -> Vec<Transaction> {
    rows.iter()
        .map(
            |row| match settled.iter().find(|settled| settled.id == row.id) {
                Some(settled) => Transaction {
                    direction: settled.direction,
                    amount: settled.amount,
                    ..row.clone()
                },
                None => row.clone(),
            },
        )
        .collect()
}

fn closing(account: &Account, rows: &[Transaction]) -> Money {
    walk(account, rows, BalanceBasis::Confirmed)
        .unwrap()
        .closing
}

fn settled(id: TxId, direction: Direction, minor: i64) -> Settled {
    Settled {
        id,
        direction,
        amount: Money::new(minor, GHS),
    }
}

#[test]
fn a_count_that_already_closes_its_gap_needs_nothing() {
    let account = wallet(50_000);
    let rows = vec![
        tx_in(account.id, Direction::Out, 12_000, days_after(0)),
        count(&account, 34_000, -4_000, days_after(1)),
    ];

    assert_eq!(settle_counts(&account, &rows).unwrap(), vec![]);
}

#[test]
fn two_counts_of_one_wallet_correct_it_once() {
    let account = wallet(50_000);
    // Each device counted 34,000 against its own 38,000 and wrote a gap of -4,000.
    let rows = vec![
        tx_in(account.id, Direction::Out, 12_000, days_after(0)),
        count(&account, 34_000, -4_000, days_after(1)),
        count(&account, 34_000, -4_000, days_after(2)),
    ];

    let settled_now = settle_counts(&account, &rows).unwrap();

    // The second count found the wallet already at 34,000: a gap of nothing, as money in.
    assert_eq!(settled_now, vec![settled(rows[2].id, Direction::In, 0)]);
    assert_eq!(
        closing(&account, &applied(&rows, &settled_now)),
        Money::new(34_000, GHS)
    );
}

#[test]
fn a_row_dated_before_a_count_is_absorbed_and_one_after_is_not() {
    let account = wallet(50_000);
    let rows = vec![
        count(&account, 34_000, -16_000, days_after(1)),
        // Arrived later, from another device: spent before the count, and after it.
        tx_in(account.id, Direction::Out, 6_000, days_after(0)),
        tx_in(account.id, Direction::Out, 1_000, days_after(2)),
    ];

    let settled_now = settle_counts(&account, &rows).unwrap();

    assert_eq!(
        settled_now,
        vec![settled(rows[0].id, Direction::Out, 10_000)]
    );
    assert_eq!(
        closing(&account, &applied(&rows, &settled_now)),
        Money::new(33_000, GHS)
    );
}

#[test]
fn a_count_above_the_balance_closes_its_gap_with_money_in() {
    let account = wallet(1_000);
    let rows = vec![count(&account, 5_000, -2_000, days_after(1))];

    assert_eq!(
        settle_counts(&account, &rows).unwrap(),
        vec![settled(rows[0].id, Direction::In, 4_000)]
    );
}

#[test]
fn an_overdrawn_count_is_a_count_like_any_other() {
    let account = wallet(1_000);
    let rows = vec![count(&account, -3_000, 0, days_after(1))];

    assert_eq!(
        settle_counts(&account, &rows).unwrap(),
        vec![settled(rows[0].id, Direction::Out, 4_000)]
    );
}

#[test]
fn a_count_covers_every_row_booked_at_its_instant_whatever_the_ids() {
    let account = wallet(10_000);
    let at = days_after(1);
    // The count's id sorts before the spend's, which would put it first on ids alone.
    let early_id = TxId::from(Uuid::from_u128(1));
    let late_id = TxId::from(Uuid::from_u128(u128::MAX));
    let rows = vec![
        Transaction {
            id: late_id,
            ..tx_in(account.id, Direction::Out, 2_000, at)
        },
        Transaction {
            id: early_id,
            ..count(&account, 7_000, -3_000, at)
        },
    ];

    let settled_now = settle_counts(&account, &rows).unwrap();

    assert_eq!(settled_now, vec![settled(early_id, Direction::Out, 1_000)]);
    let applied_rows = applied(&rows, &settled_now);
    let walked = walk(&account, &applied_rows, BalanceBasis::Confirmed).unwrap();
    assert_eq!(walked.entries.last().unwrap().transaction.id, early_id);
    assert_eq!(walked.closing, Money::new(7_000, GHS));
}

#[test]
fn deleted_and_pending_counts_are_not_walked() {
    let account = wallet(10_000);
    let mut deleted = count(&account, 1, -9_999, days_after(1));
    deleted.sync.deleted_at = Some(deleted.sync.updated_at);
    let pending = Transaction {
        status: TxStatus::Pending,
        ..count(&account, 2, -9_998, days_after(2))
    };
    let live = count(&account, 8_000, 0, days_after(3));
    let rows = vec![deleted, pending, live.clone()];

    assert_eq!(
        settle_counts(&account, &rows).unwrap(),
        vec![settled(live.id, Direction::Out, 2_000)]
    );
}

#[test]
fn a_count_in_another_currency_is_refused() {
    let account = wallet(10_000);
    let row = Transaction {
        counted: Some(Money::new(5_000, USD)),
        ..count(&account, 0, 0, days_after(1))
    };

    assert!(matches!(
        settle_counts(&account, &[row]),
        Err(LedgerError::CurrencyMismatch { found: USD, .. })
    ));
}

#[test]
fn a_gap_larger_than_any_one_row_is_refused() {
    let account = wallet(-MAX_AMOUNT_MINOR);
    let row = count(&account, 1, 0, days_after(1));

    assert!(matches!(
        settle_counts(&account, &[row]),
        Err(LedgerError::CountGapTooLarge { gap, .. }) if gap == MAX_AMOUNT_MINOR + 1
    ));
}

#[test]
fn a_gap_of_exactly_the_limit_is_allowed() {
    let account = wallet(-MAX_AMOUNT_MINOR);
    let row = count(&account, 0, 0, days_after(1));

    assert_eq!(
        settle_counts(&account, std::slice::from_ref(&row)).unwrap(),
        vec![settled(row.id, Direction::In, MAX_AMOUNT_MINOR)]
    );
}

// ---- What a row may say ----

#[test]
fn an_adjustment_must_carry_its_count_and_nothing_else_may() {
    let without = Transaction {
        source: TxSource::Adjustment,
        ..transaction()
    };
    let stray = Transaction {
        counted: Some(Money::new(1, GHS)),
        ..transaction()
    };
    let adjustment = Transaction {
        source: TxSource::Adjustment,
        counted: Some(Money::new(-5, GHS)),
        ..transaction()
    };

    assert!(matches!(
        without.validate(),
        Err(ValidationError::CountMismatch(_))
    ));
    assert!(matches!(
        stray.validate(),
        Err(ValidationError::CountMismatch(_))
    ));
    assert_eq!(adjustment.validate(), Ok(()));
}

#[test]
fn a_count_in_another_currency_or_past_the_limit_is_refused() {
    let adjustment = |counted| Transaction {
        source: TxSource::Adjustment,
        counted: Some(counted),
        ..transaction()
    };

    assert!(matches!(
        adjustment(Money::new(1, USD)).validate(),
        Err(ValidationError::CurrencyMismatch {
            field: "transaction.counted",
            ..
        })
    ));
    assert!(matches!(
        adjustment(Money::new(-MAX_AMOUNT_MINOR - 1, GHS)).validate(),
        Err(ValidationError::AmountTooLarge {
            field: "transaction.counted",
            ..
        })
    ));
    assert_eq!(
        adjustment(Money::new(-MAX_AMOUNT_MINOR, GHS)).validate(),
        Ok(())
    );
}
