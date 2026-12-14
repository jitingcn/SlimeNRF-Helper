use super::planning::{uf2_test_image, uf2_volume};
use crate::application::{
    FeaturePage,
    flash::{Action, FlashState, ImageDestination, Mode, ResultTarget},
};
use crate::features::firmware::{board_catalog::Catalog, uf2::Uf2Volume};
use crate::update::{Uf2CopyReport, Uf2FinalizationStage, UpdateOutcome};
use slimenrf_firmware_image::image::Uf2ImagePurpose;
use std::{sync::Arc, time::Instant};

const BOARD: &str = "nRF52840-SlimeNRFTracker-ProMicro";
const FILE: &str = "SlimeNRF_ProMicro_Tracker_SPI.uf2";

fn configured(
    volume: &Uf2Volume,
    bootloader: bool,
) -> (FlashState, crate::application::flash::Image) {
    let catalog = Catalog::load_embedded().unwrap();
    let mut image = uf2_test_image(bootloader);
    image.name = if bootloader {
        "update-slimenrf_promicro_bootloader-0.11.2-slimenrf_nosd.uf2"
    } else {
        FILE
    }
    .into();
    image.hints = catalog.match_filename(&image.name).into();
    let state = FlashState {
        catalog: Some(catalog),
        volumes: vec![volume.clone()],
        selected_volumes: [volume.identity.clone()].into(),
        ..FlashState::default()
    };
    (state, image)
}

fn batch(volume: &Uf2Volume) -> FlashState {
    let (mut state, image) = configured(volume, false);
    state
        .begin_uf2_batch(Action::Uf2(
            vec![volume.clone()],
            image,
            Uf2ImagePurpose::Application,
        ))
        .unwrap();
    state
}

fn complete(state: &mut FlashState, v: &Uf2Volume, outcome: UpdateOutcome) {
    state.apply_joined_operation_results(
        vec![(
            ResultTarget::generic(v.identity.clone(), v.label.clone()),
            outcome,
        )],
        Instant::now(),
    );
}

#[test]
fn only_explicit_identical_board_ids_and_a_positive_match_can_start_a_batch() {
    let (_dir, volume) = uf2_volume(BOARD);
    let (state, mut image) = configured(&volume, false);
    let mut unknown = volume.clone();
    unknown.board_id = None;
    unknown.label = "SLIMENRFTRK".into();
    let mut other = volume.clone();
    other.board_id = Some("nRF52840-other".into());
    for volumes in [vec![unknown], vec![volume.clone(), other]] {
        assert!(
            state
                .batch_board(&Action::Uf2(
                    volumes,
                    image.clone(),
                    Uf2ImagePurpose::Application
                ))
                .is_none()
        );
    }
    image.hints = Arc::default();
    assert!(
        state
            .batch_board(&Action::Uf2(
                vec![volume],
                image,
                Uf2ImagePurpose::Application
            ))
            .is_none()
    );
}

#[test]
fn first_wave_requires_a_fresh_scan_and_cannot_follow_a_replaced_drive() {
    let (_dir, volume) = uf2_volume(BOARD);
    let mut state = batch(&volume);
    assert!(state.next_batch_action().unwrap().is_none());
    let mut other = volume;
    other.identity.push_str("-new");
    state.refresh_after_job = false;
    state.apply_volumes(vec![other]);
    assert!(state.next_batch_action().is_err());
    assert!(state.pending.is_none());
}

#[test]
fn bootloader_batch_reuses_frozen_bytes_and_purpose_for_a_new_identity_at_the_same_path() {
    use crate::features::firmware::executor::CompatibilityApproval;
    use slimenrf_firmware_image::image::Nrf52Chip;
    let (_dir, volume) = uf2_volume(BOARD);
    let (mut state, image) = configured(&volume, true);
    let purpose = Uf2ImagePurpose::Bootloader(Nrf52Chip::Nrf52840);
    let bytes = image.bytes.clone();
    state
        .begin_uf2_batch(Action::Uf2(vec![volume.clone()], image, purpose))
        .unwrap();
    state.refresh_after_job = false;
    assert!(state.next_batch_action().unwrap().is_some());
    complete(&mut state, &volume, UpdateOutcome::Completed);
    state.apply_volumes(vec![]);
    state.apply_volumes(vec![volume.clone()]);
    assert!(state.next_batch_action().unwrap().is_none());
    let mut next = volume;
    next.identity.push_str("-second");
    state.apply_volumes(vec![next.clone()]);
    let Some(Action::Uf2(drives, file, next_purpose)) = state.next_batch_action().unwrap() else {
        panic!("expected a second bootloader write");
    };
    assert_eq!(drives[0].identity, next.identity);
    assert_eq!(next_purpose, purpose);
    assert!(Arc::ptr_eq(&file.bytes, &bytes));
    assert_eq!(file.approval, Some(CompatibilityApproval::Matched));
}

#[test]
fn failed_or_unconfirmed_copies_and_batch_limit_close_intake_without_replaying() {
    let (_dir, v) = uf2_volume(BOARD);
    for outcome in [
        UpdateOutcome::Failed("write failed".into()),
        UpdateOutcome::Uf2CopyUnconfirmed(Uf2CopyReport {
            completed: 512,
            total: 512,
            stage: Uf2FinalizationStage::SyncAll,
            os_error: None,
            diagnostic: "device disconnected".into(),
        }),
        UpdateOutcome::Completed,
    ] {
        let mut state = batch(&v);
        state.refresh_after_job = false;
        if outcome == UpdateOutcome::Completed {
            state
                .uf2_batch
                .as_mut()
                .unwrap()
                .seen
                .extend((1..256).map(|i| i.to_string()));
        }
        assert!(state.next_batch_action().unwrap().is_some());
        complete(&mut state, &v, outcome.clone());
        assert_eq!(state.results[0].1, outcome);
        assert!(state.error.is_some() && !state.busy());
        assert!(state.next_batch_action().unwrap().is_none());
    }
}

#[test]
fn leaving_cancelling_or_losing_discovery_revokes_the_batch_before_the_next_scan() {
    let (_dir, v) = uf2_volume(BOARD);
    for stop in [
        FlashState::navigation_changed,
        FlashState::cancel_activity,
        |s: &mut FlashState| s.set_error(Mode::Uf2, "scan failed".into()),
    ] {
        let mut state = batch(&v);
        stop(&mut state);
        state.refresh_after_job = false;
        assert!(state.next_batch_action().unwrap().is_none());
        assert!(!state.busy());
    }
}

#[gpui_kit::test]
fn reviewed_batch_uses_fresh_scans_and_stops_accepting_drives(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{
        AppContext as _, Bounds, WindowBounds, WindowOptions, px, size, test::TestWindowExt as _,
    };
    let _session = crate::test_support::UiTestSession::new(cx);
    let runtime = crate::app_runtime::AppRuntime::new().unwrap();
    let executor = runtime.executor();
    let (dir, first) = uf2_volume(BOARD);
    let (excluded_dir, excluded) = uf2_volume(BOARD);
    let (early_dir, early) = uf2_volume(BOARD);
    let (wrong_dir, wrong) = uf2_volume("nRF52840-other");
    let (next_dir, next) = uf2_volume(BOARD);
    let (mut state, image) = configured(&first, false);
    let bytes = image.bytes.clone();
    state.volumes.push(excluded.clone());
    state.apply_images(ImageDestination::Global, vec![image]);
    state.set_confirmation_policy(true);
    let (window, workbench) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1100.), px(760.)),
                ))),
                ..Default::default()
            },
            cx,
            move |window, cx| {
                cx.new(|cx| {
                    let mut this = crate::application::test_support::offline_workbench(
                        window,
                        cx,
                        crate::sessions::SessionManager::new(),
                        executor,
                    );
                    this.active_page = FeaturePage::Uf2;
                    this.preferences.minimal_firmware_confirmation = true;
                    this.flash = state;
                    this
                })
            },
        )
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("uf2-batch-review", cx);
        assert_eq!(window.find("firmware-confirm").disabled(), Some(true));
        window.click("firmware-ack", cx);
        window.click("firmware-dismiss", cx);
        assert!(!workbench.read(cx).flash.busy());
        for cancel in [true, false] {
            window.click("uf2-batch-review", cx);
            assert_eq!(window.find("firmware-confirm").disabled(), Some(true));
            window.click("firmware-ack", cx);
            window.click("firmware-confirm", cx);
            assert!(window.find("uf2-batch-stop").visible());
            assert!(workbench.read(cx).flash.pending.is_none());
            if cancel {
                window.click("uf2-batch-stop", cx);
                assert!(!workbench.read(cx).flash.busy());
            }
        }
        workbench.update(cx, |this, cx| {
            let initial = vec![first.clone(), excluded.clone(), early.clone()];
            this.apply_uf2_scan(initial.clone());
            assert!(this.flash.pending.is_none());
            this.flash.refresh_after_job = false;
            this.apply_uf2_scan(initial.clone());
            assert!(matches!(&this.flash.pending, Some(Action::Uf2(v, _, _)) if v.len() == 1 && v[0].identity == first.identity));
            // Only injected scans may supply targets. Never enumerate the host's real drives.
            this.flash.refresh_after_job = false;
            #[cfg(not(target_os = "linux"))]
            {
                crate::sessions::test_support::until(|| {
                    this.poll_flash();
                    this.flash.pending.is_none() && this.flash.job.is_none()
                });
                assert_eq!(std::fs::read(dir.path().join(FILE)).unwrap().as_slice(), &*bytes);
            }
            #[cfg(target_os = "linux")]
            {
                let _ = (&dir, &bytes);
                this.flash.pending.take();
                complete(&mut this.flash, &first, UpdateOutcome::Completed);
            }
            assert_eq!(this.flash.uf2_batch.as_ref().unwrap().completed, 1);
            this.apply_uf2_scan(initial);
            assert!(this.flash.pending.is_none());
            this.apply_uf2_scan(vec![excluded, early, wrong, next.clone()]);
            assert!(matches!(&this.flash.pending, Some(Action::Uf2(v, _, _)) if v.len() == 1 && v[0].identity == next.identity));
            cx.notify();
        });
        window.render_frame(cx);
        window.click("uf2-batch-stop", cx);
        workbench.update(cx, |this, _| {
            assert!(this.flash.uf2_batch.is_none());
            assert!(this.flash.pending.is_some());
            this.flash.refresh_after_job = false;
            #[cfg(not(target_os = "linux"))]
            {
                crate::sessions::test_support::until(|| {
                    this.poll_flash();
                    this.flash.pending.is_none() && this.flash.job.is_none()
                });
                assert_eq!(std::fs::read(next_dir.path().join(FILE)).unwrap().as_slice(), &*bytes);
            }
            #[cfg(target_os = "linux")]
            {
                let _ = &next_dir;
                this.flash.pending.take();
                complete(&mut this.flash, &next, UpdateOutcome::Completed);
            }
            assert_eq!(this.flash.results.len(), 2);
            assert_eq!(this.flash.results[0].0.key, next.identity);
            let (_later_dir, later) = uf2_volume(BOARD);
            this.apply_uf2_scan(vec![later]);
            assert!(this.flash.pending.is_none());
        });
    }).unwrap();
    for skipped in [excluded_dir, early_dir, wrong_dir] {
        assert!(!skipped.path().join(FILE).exists());
    }
}
