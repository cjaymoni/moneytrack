//! What-ifs: the outlook asked again with a planned row skipped or moved, or with a little
//! less spent each day — and the ones worth offering.
//!
//! Nothing here writes. A what-if is applied to a copy of the rows for one forecast and
//! thrown away with it; the ledger never sees it. The rules are `mt_core::whatif`'s; this
//! module adds the shapes that cross and the read they run against.

use mt_core::whatif::{self, Suggestion, WhatIf};

use crate::dto::TransactionDto;
use crate::error::BridgeError;
use crate::insights::{OutlookDto, outlook_window, outlooks};
use crate::scalar::{self, MoneyDto};
use crate::store::{Store, StoreError, blocking, transaction_out};

/// One change to ask the outlook about.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum WhatIfDto {
    /// Leave out one planned row, as if it were paused this once.
    Skip {
        /// The planned row.
        transaction_id: String,
    },
    /// Move one planned row to another moment.
    Shift {
        /// The planned row.
        transaction_id: String,
        /// When it would land instead. RFC 3339, after the forecast starts.
        to: String,
    },
    /// Spend this much less each day in one account.
    SpendLess {
        /// The account the saving stays in.
        account_id: String,
        /// How much less a day. Positive, in the account's currency.
        per_day: MoneyDto,
    },
}

impl WhatIfDto {
    /// Converts and validates.
    ///
    /// # Errors
    /// [`BridgeError`] naming the field at fault.
    pub fn to_core(&self) -> Result<WhatIf, BridgeError> {
        Ok(match self {
            Self::Skip { transaction_id } => {
                WhatIf::Skip(scalar::id("what_if.transaction_id", transaction_id)?)
            }
            Self::Shift { transaction_id, to } => WhatIf::Shift {
                id: scalar::id("what_if.transaction_id", transaction_id)?,
                to: scalar::instant("what_if.to", to)?,
            },
            Self::SpendLess {
                account_id,
                per_day,
            } => WhatIf::SpendLess {
                account_id: scalar::id("what_if.account_id", account_id)?,
                per_day: per_day.parse("what_if.per_day")?,
            },
        })
    }

    /// Renders a core what-if back.
    ///
    /// # Errors
    /// [`BridgeError::Unrepresentable`] for an instant RFC 3339 cannot spell.
    pub fn from_core(what_if: &WhatIf) -> Result<Self, BridgeError> {
        Ok(match *what_if {
            WhatIf::Skip(id) => Self::Skip {
                transaction_id: id.to_string(),
            },
            WhatIf::Shift { id, to } => Self::Shift {
                transaction_id: id.to_string(),
                to: scalar::format_instant("what_if.to", to)?,
            },
            WhatIf::SpendLess {
                account_id,
                per_day,
            } => Self::SpendLess {
                account_id: account_id.to_string(),
                per_day: per_day.into(),
            },
        })
    }
}

/// Which kind of what-if a suggestion is, so a screen can word it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WhatIfKind {
    /// Pay a planned payment the day after a planned income, rather than before it.
    PayAfter,
    /// Pause one repeating payment, once.
    Skip,
    /// Spend about what one category costs a day, less, each day.
    SpendLess,
}

/// A what-if worth offering, with what the screen needs to say it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WhatIfSuggestionDto {
    /// Which kind it is.
    pub kind: WhatIfKind,
    /// The planned payment it moves or skips; absent for spending less.
    pub transaction: Option<TransactionDto>,
    /// The planned income a payment would follow; present only for paying after.
    pub income: Option<TransactionDto>,
    /// The category whose daily cost the amount is; present only for spending less.
    pub category_id: Option<String>,
    /// The what-if to hand back to [`Store::outlook_what_if`].
    pub what_if: WhatIfDto,
}

#[uniffi::export(async_runtime = "tokio")]
impl Store {
    /// The outlook as [`Store::outlook`] gives it, with `what_ifs` applied to the planned
    /// rows first. Nothing is written.
    ///
    /// # Errors
    /// [`StoreError::Value`] for a value that will not convert or a window out of range,
    /// [`StoreError::Rule`] for a what-if that does not fit this ledger — a row that is not
    /// planned, one side of a transfer, a move to before the window, the same row twice, an
    /// unknown account or an amount not above zero — or a store error from the read.
    pub async fn outlook_what_if(
        &self,
        from: String,
        days: u16,
        what_ifs: Vec<WhatIfDto>,
    ) -> Result<Vec<OutlookDto>, StoreError> {
        let (from, until) = outlook_window(&from, days)?;
        let changes = what_ifs
            .iter()
            .map(WhatIfDto::to_core)
            .collect::<Result<Vec<_>, _>>()?;
        let snapshot = blocking("read the ledger for a what-if", {
            let store = self.device();
            move || store.snapshot()
        })
        .await?;
        let rows = whatif::apply(
            &snapshot.accounts,
            &snapshot.transactions,
            &changes,
            from,
            until,
        )
        .map_err(|reason| StoreError::Rule {
            rule: "what-if".to_owned(),
            reason: reason.to_string(),
        })?;
        outlooks(&snapshot.accounts, &rows, from, until)
    }

    /// What-ifs worth offering over `days` days from `from`: at most one of each kind, in
    /// the order a screen lists them. Empty when the ledger has nothing to suggest.
    ///
    /// # Errors
    /// [`StoreError::Value`] for an instant that does not parse or a window out of range,
    /// or a store error from the read.
    pub async fn what_if_suggestions(
        &self,
        from: String,
        days: u16,
    ) -> Result<Vec<WhatIfSuggestionDto>, StoreError> {
        let (from, until) = outlook_window(&from, days)?;
        let snapshot = blocking("read the ledger for what-ifs", {
            let store = self.device();
            move || store.snapshot()
        })
        .await?;
        whatif::suggest(&snapshot.transactions, from, until)
            .iter()
            .map(suggestion_out)
            .collect()
    }
}

fn suggestion_out(suggestion: &Suggestion<'_>) -> Result<WhatIfSuggestionDto, StoreError> {
    let (kind, transaction, income, category_id, what_if) = match suggestion {
        Suggestion::PayAfter {
            row,
            income,
            what_if,
        } => (
            WhatIfKind::PayAfter,
            Some(transaction_out(row)?),
            Some(transaction_out(income)?),
            None,
            what_if,
        ),
        Suggestion::Skip { row, what_if } => (
            WhatIfKind::Skip,
            Some(transaction_out(row)?),
            None,
            None,
            what_if,
        ),
        Suggestion::SpendLess {
            category_id,
            what_if,
        } => (
            WhatIfKind::SpendLess,
            None,
            None,
            Some(category_id.to_string()),
            what_if,
        ),
    };
    Ok(WhatIfSuggestionDto {
        kind,
        transaction,
        income,
        category_id,
        what_if: WhatIfDto::from_core(what_if)?,
    })
}
