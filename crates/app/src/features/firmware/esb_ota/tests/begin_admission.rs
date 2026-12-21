use super::super::ReceiverOpenError;
use super::{
    ABORT, ACTIVATE, BEGIN, DATA, Emulator, EsbImagePurpose, FlashGroup, RECEIVER_ID, STATUS,
    Session, Transport, VERIFY, failure, flash_groups_with, flash_with, image, info, status,
    target,
};
use crate::update::{
    OtaFailure, OtaFailureKind, OtaPhase, OtaProgressError, OtaStatusPhase, UpdateOutcome,
};
use std::{
    collections::VecDeque,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

struct BeginFixture {
    io: Emulator,
    slot: u8,
    before_admission: VecDeque<Option<[u8; 16]>>,
    replacement: Option<[u8; 16]>,
    muted_until: Option<Duration>,
    peer_stops_reporting: Option<(u8, Duration)>,
    delayed: Option<(Duration, Vec<[u8; 16]>)>,
    lose_abort: bool,
}

impl BeginFixture {
    fn new(ids: &[u8], slot: u8) -> Self {
        Self {
            io: Emulator::new(ids),
            slot,
            before_admission: VecDeque::new(),
            replacement: None,
            muted_until: None,
            peer_stops_reporting: None,
            delayed: None,
            lose_abort: false,
        }
    }
}

impl Transport for BeginFixture {
    fn write(&mut self, report: &[u8; 64]) -> Result<(), String> {
        if report[..2] == [ABORT, self.slot] && self.lose_abort {
            self.io.writes.push(*report);
            self.io.abort_writes.push((self.slot, self.io.time));
            // Unlike an ambiguous return after delivery, this ABORT is lost;
            // the unconfirmed slot remains a member of the shared DATA ring.
            return Err("HID write: ABORT did not reach the receiver".into());
        }
        let begin = report[..2] == [BEGIN, self.slot];
        if begin {
            let deferred = self.before_admission.pop_front();
            if deferred.is_some() || self.io.staging.contains_key(&self.slot) {
                // Pinned relay: BUSY leaves the slot unadmitted and an
                // identical duplicate cannot reset an admitted slot.
                self.io.writes.push(*report);
                self.io.begin_writes.push((self.slot, self.io.time));
                self.io.incoming.extend(deferred.flatten());
                return Ok(());
            }
        }
        self.io.write(report)?;
        if begin {
            if let Some(status) = self.replacement {
                *self.io.incoming.back_mut().unwrap() = status;
            }
            if let Some((delay, records)) = self.delayed.take() {
                let at = self.io.time + delay;
                self.muted_until = Some(at);
                self.io.delayed_records = Some((at, records));
            }
        }
        Ok(())
    }

    fn read(&mut self, frame: &mut [u8; 64], timeout_ms: i32) -> Result<usize, String> {
        let length = self.io.read(frame, timeout_ms)?;
        for record in frame[..length].as_chunks_mut::<16>().0 {
            if record[0] != STATUS || !matches!(record[2], 1 | 2) {
                continue;
            }
            let muted =
                record[1] == self.slot && self.muted_until.is_some_and(|at| self.io.time < at);
            let peer_offline = self.peer_stops_reporting.is_some_and(|(id, delay)| {
                record[1] == id && self.io.time >= self.io.begin_writes[0].1 + delay
            });
            if muted || peer_offline {
                *record = [0; 16];
            }
        }
        Ok(length)
    }

    fn now(&self) -> Duration {
        self.io.now()
    }

    fn reconnect(
        &mut self,
        cancel: &AtomicBool,
        deadline: Duration,
    ) -> Result<(), ReceiverOpenError> {
        self.io.reconnect(cancel, deadline)
    }
}

pub(super) fn ota_failure(outcome: &UpdateOutcome) -> &OtaFailure {
    match outcome {
        UpdateOutcome::OtaFailed(failure) => failure,
        other => panic!("Expected typed OTA failure, got {other:?}"),
    }
}

fn begin_status(id: u8, code: u8, detail: u8) -> [u8; 16] {
    let mut record = status(id, code, 0, 0);
    record[11] = detail;
    record
}

#[test]
fn missing_begin_blocks_shared_data_in_this_batch_and_later_images_even_if_abort_is_lost() {
    let cancel = AtomicBool::new(false);
    let mut io = BeginFixture::new(&[0, 1, 2], 1);
    io.muted_until = Some(Duration::MAX);
    io.lose_abort = true;
    let mut session = Session::new(io, &cancel);
    let first = image(2);
    let later = image(3);
    let groups = [
        FlashGroup {
            targets: &[target(RECEIVER_ID)],
            image: &later,
            board: "test/nrf52840",
            purpose: EsbImagePurpose::Application,
        },
        FlashGroup {
            targets: &[target(0), target(1)],
            image: &first,
            board: "test/nrf52840",
            purpose: EsbImagePurpose::Application,
        },
        FlashGroup {
            targets: &[target(2)],
            image: &later,
            board: "test/nrf52840",
            purpose: EsbImagePurpose::Application,
        },
    ];
    let outcomes = flash_groups_with(
        &mut session,
        &[&groups[0], &groups[1], &groups[2]],
        &mut |_| {},
    )
    .unwrap();
    assert!(matches!(outcomes[0].outcome, UpdateOutcome::Completed));
    assert!(matches!(
        ota_failure(&outcomes[1].outcome).kind,
        OtaFailureKind::BeginPeerUnconfirmed { slots: 0b10 }
    ));
    let unconfirmed = ota_failure(&outcomes[2].outcome);
    assert_eq!(unconfirmed.kind, OtaFailureKind::BeginUnconfirmed);
    assert!(
        unconfirmed
            .abort_error
            .as_deref()
            .is_some_and(|error| error.contains("did not reach"))
    );
    assert!(matches!(
        ota_failure(&outcomes[3].outcome).kind,
        OtaFailureKind::BeginBatchSkipped { slots: 0b10 }
    ));
    let io = &session.io.io;
    assert_eq!(
        io.begin_writes
            .iter()
            .map(|&(id, _)| id)
            .filter(|&id| id != RECEIVER_ID)
            .collect::<Vec<_>>(),
        [0, 1, 1, 1]
    );
    assert!(!io.writes.iter().any(|r| r[0] == BEGIN && r[1] == 2));
    assert!(
        !io.writes
            .iter()
            .any(|r| matches!(r[0], DATA | VERIFY | ACTIVATE) && r[1] != RECEIVER_ID)
    );
    assert_eq!(
        io.abort_writes
            .iter()
            .map(|&(id, _)| id)
            .collect::<Vec<_>>(),
        [0, 1]
    );
    assert_eq!(
        session.next_begin_at,
        io.abort_writes[1].1 + Duration::from_secs(10)
    );
    assert!(
        io.staging[&1].data.is_empty(),
        "the unconfirmed participant never receives firmware DATA"
    );
}

#[test]
fn direct_begin_refusal_allows_the_ready_peer_without_aborting_the_refused_slot() {
    let cancel = AtomicBool::new(false);
    let mut io = BeginFixture::new(&[0, 1], 1);
    io.io.ready_failure = Some(1);
    io.replacement = Some(begin_status(1, 0x10, 1));
    let mut session = Session::new(io, &cancel);
    let previous_admission = session.next_begin_at;
    let mut live_refusal = None;
    let outcomes = flash_with(
        &mut session,
        &[target(0), target(1)],
        &image(2),
        "test/nrf52840",
        &mut |progress| {
            if progress.completed == 0
                && let Some(row) = progress
                    .ota
                    .into_iter()
                    .find(|row| row.id == 1 && row.phase == OtaPhase::Failed)
            {
                live_refusal = row.error;
            }
        },
    )
    .unwrap();
    assert!(matches!(outcomes[0].outcome, UpdateOutcome::Completed));
    let refusal = ota_failure(&outcomes[1].outcome);
    assert_eq!(
        live_refusal,
        Some(OtaProgressError::Failure(refusal.clone()))
    );
    assert_eq!(refusal.kind, OtaFailureKind::TrackerBeginNeedsDirectLink);
    assert_eq!(session.io.io.begin_writes.len(), 2);
    assert!(session.io.io.abort_writes.is_empty());
    assert_eq!(session.next_begin_at, previous_admission);
}

#[test]
fn begin_busy_stays_pending_until_ready_and_does_not_retry_the_ready_peer() {
    let cancel = AtomicBool::new(false);
    let mut io = BeginFixture::new(&[0, 1], 1);
    io.before_admission.push_back(Some(begin_status(1, 0, 2)));
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(0), target(1)],
        &image(2),
        "test/nrf52840",
        &mut |_| {},
    )
    .unwrap();
    assert!(
        outcomes
            .iter()
            .all(|row| matches!(row.outcome, UpdateOutcome::Completed))
    );
    let io = &session.io.io;
    assert_eq!(
        io.begin_writes
            .iter()
            .map(|&(id, _)| id)
            .collect::<Vec<_>>(),
        [0, 1, 1]
    );
    assert!(io.abort_writes.is_empty());
}

#[test]
fn last_tracker_begin_gets_its_window_and_requires_live_ready_peers() {
    for (peer_stays_ready, delay_ms, succeeds) in [
        (true, 14_800, true),
        (false, 14_800, false),
        (true, 15_000, false),
    ] {
        let cancel = AtomicBool::new(false);
        let mut io = BeginFixture::new(&[0, 1], 1);
        io.before_admission = [Some(begin_status(1, 0, 2)), None].into();
        io.delayed = Some((Duration::from_millis(delay_ms), vec![status(1, 2, 0, 0)]));
        if !peer_stays_ready {
            io.peer_stops_reporting = Some((0, Duration::from_secs(10)));
        }
        let mut session = Session::new(io, &cancel);
        let outcomes = flash_with(
            &mut session,
            &[target(0), target(1)],
            &image(2),
            "test/nrf52840",
            &mut |_| {},
        )
        .unwrap();
        let io = &session.io.io;
        let start = io.begin_writes[0].1;
        assert_eq!(
            io.begin_writes,
            [
                (0, start),
                (1, start),
                (1, start + Duration::from_secs(3)),
                (1, start + Duration::from_secs(6)),
            ]
        );
        let reports: Vec<_> = io
            .writes
            .iter()
            .filter(|report| report[..2] == [BEGIN, 1])
            .collect();
        assert!(reports.iter().all(|report| *report == reports[0]));
        if succeeds {
            assert!(
                outcomes
                    .iter()
                    .all(|row| matches!(row.outcome, UpdateOutcome::Completed))
            );
            assert!(io.completions[0].1 > start + Duration::from_secs(20));
            assert!(io.abort_writes.is_empty());
        } else {
            assert_eq!(
                ota_failure(&outcomes[0].outcome).kind,
                OtaFailureKind::BeginUnconfirmed,
            );
            assert_eq!(
                ota_failure(&outcomes[1].outcome).kind,
                OtaFailureKind::BeginPeerUnconfirmed { slots: 1 },
            );
            assert_eq!(io.abort_writes[0].1, start + Duration::from_secs(21));
            assert!(
                !io.writes
                    .iter()
                    .any(|r| matches!(r[0], DATA | VERIFY | ACTIVATE))
            );
        }
    }
}

#[test]
fn ambiguous_begin_error_stops_only_its_batch_and_waits_for_abort_guard_before_later_batches() {
    for delay in [Duration::ZERO, Duration::from_secs(15)] {
        let cancel = AtomicBool::new(false);
        let mut io = BeginFixture::new(&[0, 1, 2], 1);
        io.replacement = Some(if delay.is_zero() {
            begin_status(1, 0x10, 0)
        } else {
            io.delayed = Some((delay, vec![begin_status(1, 0x10, 0)]));
            status(1, 0, 0, 0)
        });
        let mut session = Session::new(io, &cancel);
        let outcomes = flash_with(
            &mut session,
            &[target(0), target(1), target(2)],
            &image(2),
            "test/nrf52840",
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            ota_failure(&outcomes[0].outcome).kind,
            OtaFailureKind::BeginPeerUnconfirmed { slots: 0b10 }
        );
        assert_eq!(
            ota_failure(&outcomes[1].outcome).kind,
            OtaFailureKind::TrackerBeginUnconfirmedStatus
        );
        assert!(matches!(outcomes[2].outcome, UpdateOutcome::Completed));
        let io = &session.io.io;
        let expected_begins = if delay.is_zero() {
            vec![0, 1, 2]
        } else {
            vec![0, 1, 1, 1, 2]
        };
        assert_eq!(
            io.begin_writes
                .iter()
                .map(|&(id, _)| id)
                .collect::<Vec<_>>(),
            expected_begins
        );
        assert!(
            !io.writes
                .iter()
                .any(|r| matches!(r[0], DATA | VERIFY | ACTIVATE) && r[1] != 2)
        );
        assert_eq!(
            io.abort_writes
                .iter()
                .map(|&(id, _)| id)
                .collect::<Vec<_>>(),
            [0, 1]
        );
        let last_abort = io.abort_writes[1].1;
        let later_begin = io
            .begin_writes
            .iter()
            .find(|&&(id, _)| id == 2)
            .expect("later batch began")
            .1;
        assert!(later_begin >= last_abort + Duration::from_secs(10));
        if !delay.is_zero() {
            assert_eq!(io.abort_writes[0].1, io.begin_writes[0].1 + delay);
        }
    }
}

#[test]
fn ambiguous_begin_error_before_peer_ready_aborts_batch_and_allows_later_batches() {
    let cancel = AtomicBool::new(false);
    let mut io = BeginFixture::new(&[0, 1, 2], 1);
    io.peer_stops_reporting = Some((0, Duration::ZERO));
    io.replacement = Some(begin_status(1, 0x10, 0));
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(0), target(1), target(2)],
        &image(2),
        "test/nrf52840",
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        ota_failure(&outcomes[0].outcome).kind,
        OtaFailureKind::BeginPeerUnconfirmed { slots: 0b10 }
    );
    assert_eq!(
        ota_failure(&outcomes[1].outcome).kind,
        OtaFailureKind::TrackerBeginUnconfirmedStatus
    );
    assert!(matches!(outcomes[2].outcome, UpdateOutcome::Completed));
    let io = &session.io.io;
    assert_eq!(
        io.abort_writes
            .iter()
            .map(|&(id, _)| id)
            .collect::<Vec<_>>(),
        [0, 1]
    );
    let later_begin = io
        .begin_writes
        .iter()
        .find(|&&(id, _)| id == 2)
        .expect("later batch began")
        .1;
    assert!(later_begin >= io.abort_writes[1].1 + Duration::from_secs(10));
}

#[test]
fn ambiguous_begin_error_skips_later_batches_when_roster_oversized_or_abort_fails() {
    let cancel = AtomicBool::new(false);

    // Oversized participant count on 0x10/0 keeps later batches skipped.
    let mut oversized = begin_status(1, 0x10, 0);
    oversized[10] = 3;
    let mut io = BeginFixture::new(&[0, 1, 2], 1);
    io.replacement = Some(oversized);
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(0), target(1), target(2)],
        &image(2),
        "test/nrf52840",
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        ota_failure(&outcomes[2].outcome).kind,
        OtaFailureKind::BeginBatchSkipped { slots: 0b10 }
    );
    assert!(
        !session
            .io
            .io
            .writes
            .iter()
            .any(|r| r[0] == BEGIN && r[1] == 2)
    );

    // Failed ABORT on either slot in the stopped batch keeps later batches skipped.
    for fail_abort_slot in [0_u8, 1_u8] {
        let cancel = AtomicBool::new(false);
        let mut io = BeginFixture::new(&[0, 1, 2], 1);
        io.replacement = Some(begin_status(1, 0x10, 0));
        io.io.abort_write_error = Some(fail_abort_slot);
        let mut session = Session::new(io, &cancel);
        let outcomes = flash_with(
            &mut session,
            &[target(0), target(1), target(2)],
            &image(2),
            "test/nrf52840",
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            ota_failure(&outcomes[0].outcome).kind,
            OtaFailureKind::BeginPeerUnconfirmed { slots: 0b10 }
        );
        assert_eq!(
            ota_failure(&outcomes[1].outcome).kind,
            OtaFailureKind::TrackerBeginUnconfirmedStatus
        );
        assert!(
            ota_failure(&outcomes[usize::from(fail_abort_slot)].outcome)
                .abort_error
                .is_some()
        );
        assert_eq!(
            ota_failure(&outcomes[2].outcome).kind,
            OtaFailureKind::BeginBatchSkipped { slots: 0b10 }
        );
        assert!(
            !session
                .io
                .io
                .writes
                .iter()
                .any(|r| r[0] == BEGIN && r[1] == 2)
        );
    }
}

#[test]
fn ambiguous_retry_write_leaves_no_third_begin_or_data() {
    let cancel = AtomicBool::new(false);
    let mut io = BeginFixture::new(&[0, 1], 1);
    io.before_admission.push_back(None);
    io.io.begin_write_error = Some(1);
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(0), target(1)],
        &image(2),
        "test/nrf52840",
        &mut |_| {},
    )
    .unwrap();
    let error = ota_failure(&outcomes[1].outcome);
    assert_eq!(error.kind, OtaFailureKind::BeginUnconfirmed);
    assert!(
        error
            .diagnostic
            .as_deref()
            .is_some_and(|diagnostic| diagnostic.contains("ambiguous BEGIN failure"))
    );
    assert_eq!(
        session.io.io.begin_writes.len(),
        3,
        "one initial write per slot and the failed retry"
    );
    assert!(
        !session
            .io
            .io
            .writes
            .iter()
            .any(|r| matches!(r[0], DATA | VERIFY | ACTIVATE))
    );
}

#[test]
fn cancellation_between_begin_retries_stops_admission() {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut io = BeginFixture::new(&[0], 0);
    io.muted_until = Some(Duration::MAX);
    io.io.cancel_on_read_at = Some((Duration::from_secs(5), cancel.clone()));
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(0)],
        &image(2),
        "test/nrf52840",
        &mut |_| {},
    )
    .unwrap();
    assert!(failure(&outcomes[0].outcome).contains("cancelled"));
    let io = &session.io.io;
    assert_eq!(io.begin_writes.len(), 2);
    assert_eq!(io.abort_writes.len(), 1);
    assert!(
        !io.writes
            .iter()
            .any(|r| matches!(r[0], DATA | VERIFY | ACTIVATE))
    );
}

#[test]
fn reassignment_between_begin_retries_revokes_the_slot() {
    let cancel = AtomicBool::new(false);
    let mut io = BeginFixture::new(&[0, 1], 1);
    io.io.queue_reassignment(1);
    let records = io.io.incoming.drain(..).collect();
    io.replacement = Some(status(1, 0, 0, 0));
    io.delayed = Some((Duration::from_millis(3_500), records));
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(0), target(1)],
        &image(2),
        "test/nrf52840",
        &mut |_| {},
    )
    .unwrap();
    let error = ota_failure(&outcomes[1].outcome);
    assert!(
        error
            .diagnostic
            .as_deref()
            .is_some_and(|diagnostic| diagnostic.contains("reassigned"))
    );
    assert!(
        error
            .abort_error
            .as_deref()
            .is_some_and(|cleanup| cleanup.contains("ABORT skipped"))
    );
    let io = &session.io.io;
    assert_eq!(io.begin_writes.len(), 3);
    assert_eq!(io.abort_writes.len(), 1);
    assert_eq!(io.abort_writes[0].0, 0);
    assert!(
        !io.writes
            .iter()
            .any(|r| matches!(r[0], DATA | VERIFY | ACTIVATE))
    );
}

#[test]
fn missing_receiver_self_update_begin_is_not_replayed() {
    let cancel = AtomicBool::new(false);
    let mut io = BeginFixture::new(&[], RECEIVER_ID);
    io.muted_until = Some(Duration::MAX);
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(RECEIVER_ID)],
        &image(2),
        "test/nrf52840",
        &mut |_| {},
    )
    .unwrap();
    assert!(failure(&outcomes[0].outcome).contains("did not acknowledge ESB command 0xF2"));
    let io = &session.io.io;
    assert_eq!(io.begin_writes.len(), 1);
    assert_eq!(io.abort_writes.len(), 1);
    assert_eq!(io.abort_writes[0].0, RECEIVER_ID);
    assert!(
        !io.writes
            .iter()
            .any(|r| matches!(r[0], DATA | VERIFY | ACTIVATE))
    );
}

#[test]
fn begin_ready_cannot_authorize_data_with_an_unselected_roster_member() {
    let cancel = AtomicBool::new(false);
    let mut io = BeginFixture::new(&[0], 0);
    let mut oversized = status(0, 1, 0, 0);
    oversized[10] = 2;
    io.replacement = Some(oversized);
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(0)],
        &image(2),
        "test/nrf52840",
        &mut |_| {},
    )
    .unwrap();
    let failure = ota_failure(&outcomes[0].outcome);
    assert_eq!(failure.kind, OtaFailureKind::BeginUnconfirmed);
    assert!(failure.diagnostic.as_deref().unwrap().contains("roster"));
    assert_eq!(session.io.io.begin_writes.len(), 1);
    assert!(
        !session
            .io
            .io
            .writes
            .iter()
            .any(|r| matches!(r[0], DATA | VERIFY | ACTIVATE))
    );
}

#[test]
fn late_terminal_supersedes_ready_while_awaiting_begin_peer() {
    let cancel = AtomicBool::new(false);
    let mut io = BeginFixture::new(&[0, 1], 1);
    io.delayed = Some((
        Duration::from_millis(300),
        vec![status(0, 0x13, 0, 0), status(1, 1, 0, 0)],
    ));
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(0), target(1)],
        &image(2),
        "test/nrf52840",
        &mut |_| {},
    )
    .unwrap();
    assert!(failure(&outcomes[0].outcome).contains("exceeds device capacity"));
    assert!(matches!(outcomes[1].outcome, UpdateOutcome::Completed));
    let io = &session.io.io;
    assert_eq!(io.abort_writes.len(), 1);
    assert_eq!(io.abort_writes[0].0, 0);
    assert!(
        !io.writes
            .iter()
            .any(|r| matches!(r[0], DATA | VERIFY | ACTIVATE) && r[1] == 0)
    );
}

#[test]
fn complete_during_begin_is_not_success_or_permission_to_transfer() {
    let cancel = AtomicBool::new(false);
    let mut io = BeginFixture::new(&[0], 0);
    let image = image(2);
    io.io.ready_failure = Some(0);
    io.replacement = Some(status(0, 6, 2, image.data.len()));
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(0)],
        &image,
        "test/nrf52840",
        &mut |_| {},
    )
    .unwrap();
    assert!(failure(&outcomes[0].outcome).contains("before transfer"));
    let io = &session.io.io;
    assert_eq!(io.begin_writes.len(), 1);
    assert_eq!(io.abort_writes.len(), 1);
    assert!(
        !io.writes
            .iter()
            .any(|r| matches!(r[0], DATA | VERIFY | ACTIVATE))
    );
}

#[test]
fn begin_with_nonzero_counters_cannot_authorize_shared_data_after_ready() {
    let cancel = AtomicBool::new(false);
    let mut io = BeginFixture::new(&[0, 1, 2], 0);
    io.delayed = Some((
        Duration::from_millis(300),
        vec![status(1, 2, 1, 60), status(0, 1, 0, 0)],
    ));
    io.replacement = Some(status(0, 0, 0, 0));
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(0), target(1), target(2)],
        &image(2),
        &info().board_target,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        ota_failure(&outcomes[0].outcome).kind,
        OtaFailureKind::BeginPeerUnconfirmed { slots: 0b10 }
    );
    let retained = ota_failure(&outcomes[1].outcome);
    assert_eq!(retained.kind, OtaFailureKind::BeginUnconfirmed);
    assert!(
        retained
            .diagnostic
            .as_deref()
            .is_some_and(|error| error.contains("retained an earlier OTA session"))
    );
    assert_eq!(
        ota_failure(&outcomes[2].outcome).kind,
        OtaFailureKind::BeginBatchSkipped { slots: 0b10 }
    );
    let io = &session.io.io;
    assert_eq!(io.begin_writes.len(), 2);
    assert_eq!(
        io.abort_writes
            .iter()
            .map(|&(id, _)| id)
            .collect::<Vec<_>>(),
        [0, 1]
    );
    assert!(
        !io.writes
            .iter()
            .any(|r| matches!(r[0], DATA | VERIFY | ACTIVATE))
    );
}

#[test]
fn direct_link_detail_during_activation_stays_generic_and_keeps_cleanup() {
    let cancel = AtomicBool::new(false);
    let mut io = Emulator::new(&[0]);
    io.activation_status = Some(begin_status(0, 0x10, 1));
    let mut session = Session::new(io, &cancel);
    let outcomes = flash_with(
        &mut session,
        &[target(0)],
        &image(2),
        &info().board_target,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        ota_failure(&outcomes[0].outcome).kind,
        OtaFailureKind::OperationRefused {
            phase: OtaStatusPhase::Activate,
            detail: 1,
        }
    );
    assert_eq!(session.io.abort_writes.len(), 1);
    assert_eq!(session.io.abort_writes[0].0, 0);
}
