//! What-ifs: the outlook asked again with planned rows skipped or paid later, or with less
//! spent each day, without changing a row of the ledger.
//!
//! A what-if is applied to the rows before the walk, never to the walk's balances: the walk
//! keeps its one way of adding money up, and the outlook reads the result exactly as it reads
//! the ledger. Nothing here is written anywhere. The rows handed back exist only for the
//! forecast that asked.
//!
//! ## Spending less
//!
//! The outlook counts what is planned and nothing else, so its line already leaves out the
//! everyday spending a person has not planned. Spending less is still a true change to that
//! line: whatever is spent, the balance on each day stands that many days' saving higher. It
//! is drawn as one money-in row a day, so the line steps with it as it does for every other
//! row.
//!
//! ## Suggestions
//!
//! [`suggest`] offers what is worth asking of this ledger, the way the design names them:
//! pay the biggest planned payment after the income that follows it, pause the smallest
//! repeating payment once, or spend about what the biggest everyday category costs a day.
//! Each is a [`WhatIf`] ready to apply; the words are the screen's.

use std::collections::{BTreeMap, HashMap, HashSet};

use thiserror::Error;
use time::{Duration, OffsetDateTime};

use crate::enums::{Direction, TxSource, TxStatus};
use crate::ids::{self, AccountId, CategoryId, NO_DEVICE, TxId};
use crate::model::{Account, SyncMeta, Transaction};
use crate::money::{Currency, Money, MoneyError};

/// How far back [`suggest`] looks to see what everyday spending costs a day.
pub const LOOK_BACK_DAYS: i64 = 30;

/// The label on the rows spending less adds, one a day.
pub const SPEND_LESS_LABEL: &str = "Spending less";

/// One change to ask the outlook about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhatIf {
    /// Leave out one planned row, as if it were paused this once.
    Skip(TxId),
    /// Move one planned row to another moment, as if paid later or earlier.
    Shift {
        /// The planned row.
        id: TxId,
        /// When it would land instead.
        to: OffsetDateTime,
    },
    /// Spend this much less each day in one account, from the day after the window opens.
    SpendLess {
        /// The account the saving stays in.
        account_id: AccountId,
        /// How much less a day. Positive, in the account's currency.
        per_day: Money,
    },
}

/// Why a what-if could not be applied.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WhatIfError {
    /// The row is not in the ledger, or has already happened: only a planned row can be
    /// skipped or moved.
    #[error("{0} is not a planned row in this ledger")]
    NotPlanned(TxId),
    /// The row is one leg of a transfer, which moves only as a pair.
    #[error("{0} is one side of a transfer between your own accounts")]
    Transfer(TxId),
    /// The row would be moved to the start of the window or before it, where the outlook
    /// has already counted everything.
    #[error("{0} cannot be moved to before the forecast starts")]
    IntoThePast(TxId),
    /// The same row is the subject of two what-ifs at once.
    #[error("{0} is skipped or moved twice")]
    Twice(TxId),
    /// Spending less needs an account in this ledger.
    #[error("no account {0}")]
    UnknownAccount(AccountId),
    /// Spending less needs an amount above zero, in the account's own currency.
    #[error("spending less needs an amount above zero in {0}")]
    Amount(&'static str),
    /// The arithmetic overflowed.
    #[error(transparent)]
    Money(#[from] MoneyError),
}

/// The rows of every account with `what_ifs` applied, for a window from `from` to `until`.
///
/// Rows are handed back in no particular order; the walk sorts its own.
///
/// # Errors
/// [`WhatIfError`] naming the first what-if that does not fit this ledger. Nothing is
/// applied when one does not.
pub fn apply(
    accounts: &[Account],
    rows: &[Transaction],
    what_ifs: &[WhatIf],
    from: OffsetDateTime,
    until: OffsetDateTime,
) -> Result<Vec<Transaction>, WhatIfError> {
    let mut skipped = HashSet::new();
    let mut moved = HashMap::new();
    let mut added = Vec::new();
    for what_if in what_ifs {
        match *what_if {
            WhatIf::Skip(id) => {
                planned(rows, id, from)?;
                if !skipped.insert(id) || moved.contains_key(&id) {
                    return Err(WhatIfError::Twice(id));
                }
            }
            WhatIf::Shift { id, to } => {
                planned(rows, id, from)?;
                if to <= from {
                    return Err(WhatIfError::IntoThePast(id));
                }
                if skipped.contains(&id) || moved.insert(id, to).is_some() {
                    return Err(WhatIfError::Twice(id));
                }
            }
            WhatIf::SpendLess {
                account_id,
                per_day,
            } => {
                let account = accounts
                    .iter()
                    .find(|account| account.id == account_id)
                    .ok_or(WhatIfError::UnknownAccount(account_id))?;
                if per_day.currency() != account.currency {
                    return Err(WhatIfError::Amount("the account's currency"));
                }
                if per_day.minor() <= 0 {
                    return Err(WhatIfError::Amount(per_day.currency().name()));
                }
                added.extend(savings(account_id, per_day, from, until));
            }
        }
    }

    let mut out: Vec<Transaction> = rows
        .iter()
        .filter(|row| !skipped.contains(&row.id))
        .map(|row| {
            let mut row = row.clone();
            if let Some(to) = moved.get(&row.id) {
                row.booked_at = *to;
            }
            row
        })
        .collect();
    out.extend(added);
    Ok(out)
}

/// Checks that `id` names a planned row, not a transfer leg, still ahead of `from`.
fn planned(rows: &[Transaction], id: TxId, from: OffsetDateTime) -> Result<(), WhatIfError> {
    let row = rows
        .iter()
        .find(|row| row.id == id && row.status == TxStatus::Pending && row.booked_at > from)
        .ok_or(WhatIfError::NotPlanned(id))?;
    if row.is_transfer() {
        return Err(WhatIfError::Transfer(id));
    }
    Ok(())
}

/// One money-in row a day for every whole day after `from` up to `until`.
///
/// Their ids are derived from the account and the day, so asking twice gives the same rows,
/// and no two days share one.
fn savings(
    account_id: AccountId,
    per_day: Money,
    from: OffsetDateTime,
    until: OffsetDateTime,
) -> Vec<Transaction> {
    let mut rows = Vec::new();
    let mut day: u32 = 1;
    loop {
        let at = from + Duration::days(i64::from(day));
        if at > until {
            return rows;
        }
        rows.push(Transaction {
            id: TxId::from_uuid(ids::derived(
                b"what-if/spend-less",
                &[account_id.as_uuid().as_bytes(), &day.to_be_bytes()],
            )),
            account_id,
            direction: Direction::In,
            amount: per_day,
            booked_at: at,
            category_id: None,
            label: SPEND_LESS_LABEL.to_owned(),
            counterparty: None,
            note: None,
            status: TxStatus::Pending,
            source: TxSource::Manual,
            source_ref: None,
            external_id: None,
            recurring_id: None,
            transfer_id: None,
            counted: None,
            sync: SyncMeta {
                created_at: from,
                updated_at: from,
                deleted_at: None,
                device_id: NO_DEVICE,
            },
        });
        day += 1;
    }
}

/// A what-if worth offering, with what the screen needs to say it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suggestion<'a> {
    /// Pay `row` the day after `income` lands, rather than before it.
    PayAfter {
        /// The planned payment.
        row: &'a Transaction,
        /// The planned income it would follow.
        income: &'a Transaction,
        /// The what-if to apply.
        what_if: WhatIf,
    },
    /// Pause one repeating payment, once.
    Skip {
        /// The planned payment.
        row: &'a Transaction,
        /// The what-if to apply.
        what_if: WhatIf,
    },
    /// Spend about what one category costs a day, less, each day.
    SpendLess {
        /// The category whose daily cost the amount is.
        category_id: CategoryId,
        /// The what-if to apply.
        what_if: WhatIf,
    },
}

/// What-ifs worth asking of this ledger over the window from `from` to `until`, at most one
/// of each kind, in the order the design lists them.
///
/// - **Pay after**: the biggest planned payment with a planned income in the same account
///   after it inside the window, moved to a day after that income.
/// - **Skip**: the smallest repeating payment planned in the window, other than the one
///   paid after, at its first date.
/// - **Spend less**: the category with the most everyday spending — confirmed, not
///   repeating, not a transfer — over the [`LOOK_BACK_DAYS`] before `from`, at its daily
///   cost rounded down to whole units, in the account that spent most of it. Left out when
///   that is under one unit a day.
#[must_use]
pub fn suggest<'a>(
    rows: &'a [Transaction],
    from: OffsetDateTime,
    until: OffsetDateTime,
) -> Vec<Suggestion<'a>> {
    let ahead: Vec<&Transaction> = rows
        .iter()
        .filter(|row| {
            row.status == TxStatus::Pending
                && !row.is_transfer()
                && row.booked_at > from
                && row.booked_at <= until
        })
        .collect();

    let mut out = Vec::new();
    let pay_after = pay_after(&ahead);
    if let Some(suggestion) = &pay_after {
        out.push(suggestion.clone());
    }
    let shifted = match pay_after {
        Some(Suggestion::PayAfter { row, .. }) => row.recurring_id,
        _ => None,
    };
    if let Some(row) = ahead
        .iter()
        .filter(|row| {
            row.direction == Direction::Out
                && row.recurring_id.is_some()
                && row.recurring_id != shifted
        })
        .min_by_key(|row| (row.amount.minor(), row.booked_at))
    {
        out.push(Suggestion::Skip {
            row,
            what_if: WhatIf::Skip(row.id),
        });
    }
    if let Some(suggestion) = spend_less(rows, from) {
        out.push(suggestion);
    }
    out
}

fn pay_after<'a>(ahead: &[&'a Transaction]) -> Option<Suggestion<'a>> {
    ahead
        .iter()
        .filter(|row| row.direction == Direction::Out)
        .filter_map(|row| {
            ahead
                .iter()
                .filter(|income| {
                    income.direction == Direction::In
                        && income.account_id == row.account_id
                        && income.booked_at > row.booked_at
                })
                .min_by_key(|income| income.booked_at)
                .map(|income| (*row, *income))
        })
        .max_by_key(|(row, _)| (row.amount.minor(), std::cmp::Reverse(row.booked_at)))
        .map(|(row, income)| Suggestion::PayAfter {
            row,
            income,
            what_if: WhatIf::Shift {
                id: row.id,
                to: income.booked_at + Duration::days(1),
            },
        })
}

fn spend_less(rows: &[Transaction], from: OffsetDateTime) -> Option<Suggestion<'_>> {
    let since = from - Duration::days(LOOK_BACK_DAYS);
    // Per category, then per account inside it; BTreeMap so ties settle the same way every
    // time rather than by hash order.
    let mut spent: BTreeMap<(CategoryId, Currency), BTreeMap<AccountId, i64>> = BTreeMap::new();
    for row in rows.iter().filter(|row| {
        row.status == TxStatus::Confirmed
            && row.direction == Direction::Out
            && !row.is_transfer()
            && row.recurring_id.is_none()
            && row.booked_at > since
            && row.booked_at <= from
    }) {
        let Some(category) = row.category_id else {
            continue;
        };
        let by_account = spent.entry((category, row.amount.currency())).or_default();
        let total = by_account.entry(row.account_id).or_insert(0);
        *total = total.saturating_add(row.amount.minor());
    }
    let ((category_id, currency), by_account) =
        spent.into_iter().max_by_key(|(_, by_account)| {
            by_account
                .values()
                .fold(0i64, |sum, minor| sum.saturating_add(*minor))
        })?;
    let total = by_account
        .values()
        .fold(0i64, |sum, minor| sum.saturating_add(*minor));
    let scale = currency.scale();
    let per_day = total / LOOK_BACK_DAYS / scale * scale;
    if per_day <= 0 {
        return None;
    }
    let (account_id, _) = by_account.into_iter().max_by_key(|(_, minor)| *minor)?;
    Some(Suggestion::SpendLess {
        category_id,
        what_if: WhatIf::SpendLess {
            account_id,
            per_day: Money::new(per_day, currency),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::AccountKind;
    use crate::ids::RecurringId;
    use time::macros::datetime;
    use uuid::Uuid;

    const FROM: OffsetDateTime = datetime!(2026-11-10 12:00 UTC);
    const UNTIL: OffsetDateTime = datetime!(2026-12-10 12:00 UTC);

    fn ghs() -> Currency {
        Currency::parse("GHS").unwrap()
    }

    fn cedis(minor: i64) -> Money {
        Money::new(minor, ghs())
    }

    fn account(n: u128) -> Account {
        Account {
            id: AccountId::from_uuid(Uuid::from_u128(n)),
            name: format!("Account {n}"),
            kind: AccountKind::Momo,
            currency: ghs(),
            opening_balance: cedis(0),
            archived_at: None,
            sort_order: 0,
            sync: meta(),
        }
    }

    fn meta() -> SyncMeta {
        SyncMeta {
            created_at: FROM,
            updated_at: FROM,
            deleted_at: None,
            device_id: NO_DEVICE,
        }
    }

    fn row(
        n: u128,
        account: &Account,
        direction: Direction,
        minor: i64,
        at: OffsetDateTime,
        status: TxStatus,
    ) -> Transaction {
        Transaction {
            id: TxId::from_uuid(Uuid::from_u128(1000 + n)),
            account_id: account.id,
            direction,
            amount: cedis(minor),
            booked_at: at,
            category_id: None,
            label: format!("Row {n}"),
            counterparty: None,
            note: None,
            status,
            source: TxSource::Manual,
            source_ref: None,
            external_id: None,
            recurring_id: None,
            transfer_id: None,
            counted: None,
            sync: meta(),
        }
    }

    fn series(mut row: Transaction, n: u128) -> Transaction {
        row.recurring_id = Some(RecurringId::from_uuid(Uuid::from_u128(5000 + n)));
        row
    }

    fn filed(mut row: Transaction, n: u128) -> Transaction {
        row.category_id = Some(CategoryId::from_uuid(Uuid::from_u128(9000 + n)));
        row
    }

    #[test]
    fn a_skipped_row_leaves_and_a_shifted_one_moves() {
        let momo = account(1);
        let rent = row(
            1,
            &momo,
            Direction::Out,
            140_000,
            datetime!(2026-11-25 9:00 UTC),
            TxStatus::Pending,
        );
        let dstv = row(
            2,
            &momo,
            Direction::Out,
            16_000,
            datetime!(2026-11-26 9:00 UTC),
            TxStatus::Pending,
        );
        let to = datetime!(2026-11-29 9:00 UTC);
        let out = apply(
            &[momo],
            &[rent.clone(), dstv.clone()],
            &[WhatIf::Skip(dstv.id), WhatIf::Shift { id: rent.id, to }],
            FROM,
            UNTIL,
        )
        .unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, rent.id);
        assert_eq!(out[0].booked_at, to);
    }

    #[test]
    fn only_planned_rows_ahead_can_be_skipped_or_moved() {
        let momo = account(1);
        let paid = row(
            1,
            &momo,
            Direction::Out,
            500,
            datetime!(2026-11-08 9:00 UTC),
            TxStatus::Confirmed,
        );
        let past = row(
            2,
            &momo,
            Direction::Out,
            500,
            datetime!(2026-11-08 9:00 UTC),
            TxStatus::Pending,
        );
        let rows = [paid.clone(), past.clone()];
        assert_eq!(
            apply(
                std::slice::from_ref(&momo),
                &rows,
                &[WhatIf::Skip(paid.id)],
                FROM,
                UNTIL
            ),
            Err(WhatIfError::NotPlanned(paid.id))
        );
        assert_eq!(
            apply(
                std::slice::from_ref(&momo),
                &rows,
                &[WhatIf::Skip(past.id)],
                FROM,
                UNTIL
            ),
            Err(WhatIfError::NotPlanned(past.id))
        );
        let missing = TxId::from_uuid(Uuid::from_u128(77));
        assert_eq!(
            apply(&[momo], &rows, &[WhatIf::Skip(missing)], FROM, UNTIL),
            Err(WhatIfError::NotPlanned(missing))
        );
    }

    #[test]
    fn a_transfer_leg_and_a_move_into_the_past_are_refused() {
        let momo = account(1);
        let mut leg = row(
            1,
            &momo,
            Direction::Out,
            500,
            datetime!(2026-11-20 9:00 UTC),
            TxStatus::Pending,
        );
        leg.transfer_id = Some(crate::ids::TransferId::from_uuid(Uuid::from_u128(3)));
        let rent = row(
            2,
            &momo,
            Direction::Out,
            500,
            datetime!(2026-11-20 9:00 UTC),
            TxStatus::Pending,
        );
        let rows = [leg.clone(), rent.clone()];
        assert_eq!(
            apply(
                std::slice::from_ref(&momo),
                &rows,
                &[WhatIf::Skip(leg.id)],
                FROM,
                UNTIL
            ),
            Err(WhatIfError::Transfer(leg.id))
        );
        assert_eq!(
            apply(
                std::slice::from_ref(&momo),
                &rows,
                &[WhatIf::Shift {
                    id: rent.id,
                    to: FROM
                }],
                FROM,
                UNTIL
            ),
            Err(WhatIfError::IntoThePast(rent.id))
        );
        assert_eq!(
            apply(
                &[momo],
                &rows,
                &[
                    WhatIf::Skip(rent.id),
                    WhatIf::Shift {
                        id: rent.id,
                        to: UNTIL
                    }
                ],
                FROM,
                UNTIL
            ),
            Err(WhatIfError::Twice(rent.id))
        );
    }

    #[test]
    fn spending_less_adds_one_saving_a_day_through_the_window() {
        let momo = account(1);
        let per_day = cedis(2_000);
        let out = apply(
            std::slice::from_ref(&momo),
            &[],
            &[WhatIf::SpendLess {
                account_id: momo.id,
                per_day,
            }],
            FROM,
            UNTIL,
        )
        .unwrap();
        assert_eq!(out.len(), 30);
        assert!(out.iter().all(|row| row.direction == Direction::In
            && row.amount == per_day
            && row.label == SPEND_LESS_LABEL));
        assert_eq!(
            out.first().map(|row| row.booked_at),
            Some(datetime!(2026-11-11 12:00 UTC))
        );
        assert_eq!(out.last().map(|row| row.booked_at), Some(UNTIL));
        let unique: HashSet<TxId> = out.iter().map(|row| row.id).collect();
        assert_eq!(unique.len(), 30);
        let again = apply(
            &[momo],
            &[],
            &[WhatIf::SpendLess {
                account_id: account(1).id,
                per_day,
            }],
            FROM,
            UNTIL,
        )
        .unwrap();
        assert_eq!(
            again.first().map(|row| row.id),
            out.first().map(|row| row.id)
        );
    }

    #[test]
    fn spending_less_needs_a_known_account_and_an_amount_above_zero() {
        let momo = account(1);
        let stranger = account(2).id;
        assert_eq!(
            apply(
                std::slice::from_ref(&momo),
                &[],
                &[WhatIf::SpendLess {
                    account_id: stranger,
                    per_day: cedis(100)
                }],
                FROM,
                UNTIL
            ),
            Err(WhatIfError::UnknownAccount(stranger))
        );
        assert!(matches!(
            apply(
                std::slice::from_ref(&momo),
                &[],
                &[WhatIf::SpendLess {
                    account_id: momo.id,
                    per_day: cedis(0)
                }],
                FROM,
                UNTIL
            ),
            Err(WhatIfError::Amount(_))
        ));
        let dollars = Money::new(100, Currency::parse("USD").unwrap());
        assert!(matches!(
            apply(
                std::slice::from_ref(&momo),
                &[],
                &[WhatIf::SpendLess {
                    account_id: momo.id,
                    per_day: dollars
                }],
                FROM,
                UNTIL
            ),
            Err(WhatIfError::Amount(_))
        ));
    }

    #[test]
    fn suggestions_pay_the_biggest_payment_after_income_pause_the_smallest_series_and_spend_less() {
        let momo = account(1);
        let rent = series(
            row(
                1,
                &momo,
                Direction::Out,
                140_000,
                datetime!(2026-11-25 9:00 UTC),
                TxStatus::Pending,
            ),
            1,
        );
        let dstv = series(
            row(
                2,
                &momo,
                Direction::Out,
                16_000,
                datetime!(2026-11-26 9:00 UTC),
                TxStatus::Pending,
            ),
            2,
        );
        let gym = series(
            row(
                3,
                &momo,
                Direction::Out,
                25_000,
                datetime!(2026-11-27 9:00 UTC),
                TxStatus::Pending,
            ),
            3,
        );
        let salary = series(
            row(
                4,
                &momo,
                Direction::In,
                420_000,
                datetime!(2026-11-28 9:00 UTC),
                TxStatus::Pending,
            ),
            4,
        );
        let lunch = filed(
            row(
                5,
                &momo,
                Direction::Out,
                30_000,
                datetime!(2026-11-05 13:00 UTC),
                TxStatus::Confirmed,
            ),
            1,
        );
        let dinner = filed(
            row(
                6,
                &momo,
                Direction::Out,
                33_000,
                datetime!(2026-11-08 20:00 UTC),
                TxStatus::Confirmed,
            ),
            1,
        );
        let fuel = filed(
            row(
                7,
                &momo,
                Direction::Out,
                40_000,
                datetime!(2026-11-09 8:00 UTC),
                TxStatus::Confirmed,
            ),
            2,
        );
        let rows = [
            rent.clone(),
            dstv.clone(),
            gym,
            salary.clone(),
            lunch,
            dinner,
            fuel,
        ];

        let suggestions = suggest(&rows, FROM, UNTIL);
        assert_eq!(suggestions.len(), 3);
        assert_eq!(
            suggestions[0],
            Suggestion::PayAfter {
                row: &rows[0],
                income: &rows[3],
                what_if: WhatIf::Shift {
                    id: rent.id,
                    to: datetime!(2026-11-29 9:00 UTC)
                }
            }
        );
        assert_eq!(
            suggestions[1],
            Suggestion::Skip {
                row: &rows[1],
                what_if: WhatIf::Skip(dstv.id)
            }
        );
        // 630.00 on eating out over thirty days is 21.00 a day, whole cedis.
        assert_eq!(
            suggestions[2],
            Suggestion::SpendLess {
                category_id: CategoryId::from_uuid(Uuid::from_u128(9001)),
                what_if: WhatIf::SpendLess {
                    account_id: momo.id,
                    per_day: cedis(2_100)
                },
            }
        );
    }

    #[test]
    fn nothing_planned_and_little_spent_suggests_nothing() {
        let momo = account(1);
        let crumbs = filed(
            row(
                1,
                &momo,
                Direction::Out,
                2_000,
                datetime!(2026-11-05 13:00 UTC),
                TxStatus::Confirmed,
            ),
            1,
        );
        assert!(suggest(&[crumbs], FROM, UNTIL).is_empty());
        assert!(suggest(&[], FROM, UNTIL).is_empty());
    }

    #[test]
    fn a_payment_with_no_income_after_it_is_not_offered_to_pay_later() {
        let momo = account(1);
        let salary = row(
            1,
            &momo,
            Direction::In,
            420_000,
            datetime!(2026-11-12 9:00 UTC),
            TxStatus::Pending,
        );
        let rent = row(
            2,
            &momo,
            Direction::Out,
            140_000,
            datetime!(2026-11-25 9:00 UTC),
            TxStatus::Pending,
        );
        assert!(
            suggest(&[salary, rent], FROM, UNTIL)
                .iter()
                .all(|s| !matches!(s, Suggestion::PayAfter { .. }))
        );
    }
}
