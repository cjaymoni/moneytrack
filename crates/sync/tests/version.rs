//! Which copy of a row wins, from both devices' side.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use mt_core::ids::DeviceId;
use mt_core::model::SyncMeta;
use mt_sync::version::{Decision, Local, Version, decide};
use time::macros::datetime;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

fn device(n: u128) -> DeviceId {
    DeviceId::from_uuid(Uuid::from_u128(n))
}

const PHONE: u128 = 1;
const MAC: u128 = 2;

fn at(when: OffsetDateTime, by: u128) -> Version {
    Version::new(when, device(by))
}

fn sent(version: Version) -> Option<Local> {
    Some(Local {
        version,
        is_unsent: false,
    })
}

fn unsent(version: Version) -> Option<Local> {
    Some(Local {
        version,
        is_unsent: true,
    })
}

const NOON: OffsetDateTime = datetime!(2026-12-05 12:00 UTC);

#[test]
fn a_row_never_seen_is_written() {
    assert_eq!(decide(None, at(NOON, MAC)), Decision::Insert);
}

#[test]
fn the_later_write_wins_from_either_side() {
    let earlier = at(NOON, PHONE);
    let later = at(NOON + Duration::seconds(1), MAC);

    assert_eq!(
        decide(sent(earlier), later),
        Decision::Replace {
            overwrites_unsent: false
        }
    );
    assert_eq!(decide(sent(later), earlier), Decision::Keep);
}

#[test]
fn a_millisecond_is_enough_to_be_later() {
    let earlier = at(NOON, MAC);
    let later = at(NOON + Duration::milliseconds(1), PHONE);

    assert!(later > earlier);
    assert_eq!(decide(sent(later), earlier), Decision::Keep);
}

#[test]
fn finer_digits_than_the_store_keeps_are_the_same_write() {
    let stored = at(NOON + Duration::milliseconds(7), PHONE);
    let arrived = at(
        NOON + Duration::milliseconds(7) + Duration::microseconds(450),
        PHONE,
    );

    assert_eq!(arrived, stored);
    assert_eq!(decide(unsent(stored), arrived), Decision::Same);
    assert_eq!(arrived.updated_at(), NOON + Duration::milliseconds(7));
}

#[test]
fn before_1970_a_time_is_cut_to_the_earlier_millisecond_as_the_store_cuts_it() {
    let late_1969 = datetime!(1969-12-31 23:59:59.999_450 UTC);
    assert_eq!(
        at(late_1969, PHONE).updated_at(),
        datetime!(1969-12-31 23:59:59.999 UTC)
    );
}

#[test]
fn two_writes_in_the_same_instant_are_settled_by_device_the_same_way_on_both() {
    let from_phone = at(NOON, PHONE);
    let from_mac = at(NOON, MAC);

    // The Mac's id is the higher, so its write wins on both devices.
    assert_eq!(
        decide(sent(from_phone), from_mac),
        Decision::Replace {
            overwrites_unsent: false
        }
    );
    assert_eq!(decide(sent(from_mac), from_phone), Decision::Keep);
}

#[test]
fn the_same_write_seen_twice_changes_nothing() {
    let write = at(NOON, PHONE);
    assert_eq!(decide(sent(write), write), Decision::Same);
    assert_eq!(decide(unsent(write), write), Decision::Same);
}

#[test]
fn an_unsent_change_overwritten_by_a_newer_one_is_reported_as_lost() {
    let mine = at(NOON, PHONE);
    let theirs = at(NOON + Duration::minutes(5), MAC);

    assert_eq!(
        decide(unsent(mine), theirs),
        Decision::Replace {
            overwrites_unsent: true
        }
    );
}

#[test]
fn an_unsent_change_newer_than_what_arrives_is_kept_to_go_out() {
    let mine = at(NOON + Duration::minutes(5), PHONE);
    let theirs = at(NOON, MAC);

    assert_eq!(decide(unsent(mine), theirs), Decision::Keep);
}

/// A row's sync columns as the store keeps them.
fn sync(updated_at: OffsetDateTime, deleted_at: Option<OffsetDateTime>, by: u128) -> SyncMeta {
    SyncMeta {
        created_at: NOON - Duration::days(1),
        updated_at,
        deleted_at,
        device_id: device(by),
    }
}

#[test]
fn a_deletion_is_a_write_like_any_other() {
    let edited = sync(NOON, None, PHONE);
    let deleted_later = sync(
        NOON + Duration::minutes(1),
        Some(NOON + Duration::minutes(1)),
        MAC,
    );

    // A delete newer than the edit wins, so the row stays gone on both devices...
    assert_eq!(
        decide(sent(Version::of(&edited)), Version::of(&deleted_later)),
        Decision::Replace {
            overwrites_unsent: false
        }
    );
    assert_eq!(
        decide(sent(Version::of(&deleted_later)), Version::of(&edited)),
        Decision::Keep
    );

    // ...and an edit newer than the delete brings it back, on both.
    let restored = sync(NOON + Duration::minutes(2), None, PHONE);
    assert_eq!(
        decide(sent(Version::of(&deleted_later)), Version::of(&restored)),
        Decision::Replace {
            overwrites_unsent: false
        }
    );
}

#[test]
fn any_two_devices_agree_on_the_winner() {
    // Every pairing of a few times and devices: whatever one side decides, the other side
    // decides the opposite, so both end holding the same copy.
    let times = [
        NOON,
        NOON + Duration::milliseconds(1),
        NOON + Duration::hours(3),
    ];
    let devices = [PHONE, MAC, 3];
    let versions: Vec<Version> = times
        .iter()
        .flat_map(|when| devices.iter().map(move |by| at(*when, *by)))
        .collect();

    for a in &versions {
        for b in &versions {
            let at_a = decide(sent(*a), *b);
            let at_b = decide(sent(*b), *a);
            let agreed = match (at_a, at_b) {
                (Decision::Same, Decision::Same) => a == b,
                (Decision::Replace { .. }, Decision::Keep) => b > a,
                (Decision::Keep, Decision::Replace { .. }) => a > b,
                _ => false,
            };
            assert!(agreed, "{a:?} vs {b:?}: {at_a:?} and {at_b:?}");
        }
    }
}
