use super::*;

const MAX_BATCH_VOLUMES: usize = 256;

pub(super) struct Uf2Batch {
    pub(super) board_id: String,
    pub(super) image: Image,
    pub(super) purpose: Uf2ImagePurpose,
    pub(super) first: Option<Vec<uf2::Uf2Volume>>,
    pub(super) seen: BTreeSet<String>,
    pub(super) in_flight: BTreeSet<String>,
    pub(super) completed: usize,
}

impl Workbench {
    pub(super) fn confirm_flash_review(&mut self) {
        let Some(action) = self.flash.take_confirmed_action() else {
            return;
        };
        if !std::mem::take(&mut self.flash.batch_review) {
            self.reserve_flash_action(action);
            return;
        }
        if self.active_page != FeaturePage::Uf2 || self.flash_mode() != Mode::Uf2 {
            return;
        }
        if let Err(error) = self.flash.begin_uf2_batch(action) {
            self.flash.set_error(Mode::Uf2, error);
        }
    }
}

impl FlashState {
    pub(super) fn batch_board<'a>(&self, action: &'a Action) -> Option<&'a str> {
        let Action::Uf2(volumes, _, _) = action else {
            return None;
        };
        let board = volumes.first()?.board_id.as_deref()?;
        if !volumes.iter().all(|v| v.board_id.as_deref() == Some(board))
            || planning::action_compatibility(action, self.catalog.as_ref())
                != Compatibility::Matched
        {
            return None;
        }
        Some(board)
    }

    pub(super) fn begin_uf2_batch(&mut self, action: Action) -> Result<(), String> {
        let board_id = self
            .batch_board(&action)
            .ok_or_else(|| tr("firmware.uf2.batch_invalid"))?
            .to_owned();
        let Action::Uf2(volumes, image, purpose) = action else {
            unreachable!();
        };
        if self.volumes.len() > MAX_BATCH_VOLUMES {
            return Err(tr("firmware.uf2.batch_limit"));
        }
        self.uf2_batch = Some(Uf2Batch {
            board_id,
            image,
            purpose,
            first: Some(volumes),
            seen: self.volumes.iter().map(|v| v.identity.clone()).collect(),
            in_flight: BTreeSet::new(),
            completed: 0,
        });
        self.results.clear();
        self.result_notes.clear();
        self.last_progress = None;
        self.error = None;
        self.refresh_after_job = true;
        Ok(())
    }

    pub(super) fn stop_uf2_batch(&mut self) {
        self.uf2_batch = None;
    }

    pub(super) fn next_batch_action(&mut self) -> Result<Option<Action>, String> {
        let Some(batch) = self.uf2_batch.as_mut() else {
            return Ok(None);
        };
        if batch.first.is_some() {
            batch
                .seen
                .extend(self.volumes.iter().map(|v| v.identity.clone()));
            if batch.seen.len() > MAX_BATCH_VOLUMES {
                return Err(tr("firmware.uf2.batch_limit"));
            }
            // A scan already running at confirmation can exclude drives, but cannot start a copy.
            if self.refresh_after_job {
                return Ok(None);
            }
        }
        let targets = if let Some(first) = batch.first.take() {
            if first.iter().any(|old| {
                !self.volumes.iter().any(|live| {
                    live.identity == old.identity
                        && live.mount == old.mount
                        && live.board_id == old.board_id
                        && live.label == old.label
                })
            }) {
                return Err(tr("firmware.uf2.batch_invalid"));
            }
            first
        } else {
            let mut arrivals = Vec::new();
            for volume in &self.volumes {
                if volume.board_id.as_deref() != Some(batch.board_id.as_str())
                    || batch.seen.contains(&volume.identity)
                {
                    continue;
                }
                if batch.seen.len() == MAX_BATCH_VOLUMES {
                    return Err(tr("firmware.uf2.batch_limit"));
                }
                batch.seen.insert(volume.identity.clone());
                arrivals.push(volume.clone());
            }
            if arrivals.is_empty() {
                return Ok(None);
            }
            arrivals
        };
        let category = match batch.purpose {
            Uf2ImagePurpose::Application => ImageCategory::Application,
            Uf2ImagePurpose::Bootloader(_) => ImageCategory::Bootloader,
        };
        let mut action = planning::plan_uf2_action(
            self.catalog.as_ref(),
            category,
            targets,
            batch.image.clone(),
            ConfirmationPolicy::Standard,
        )?;
        let Action::Uf2(volumes, _, purpose) = &action else {
            unreachable!();
        };
        if *purpose != batch.purpose
            || planning::action_compatibility(&action, self.catalog.as_ref())
                != Compatibility::Matched
        {
            return Err(tr("firmware.uf2.batch_invalid"));
        }
        batch
            .in_flight
            .extend(volumes.iter().map(|v| v.identity.clone()));
        action.approve(firmware_update::CompatibilityApproval::Matched);
        Ok(Some(action))
    }

    pub(super) fn finish_uf2_batch_wave(&mut self, results: &[(ResultTarget, UpdateOutcome)]) {
        let Some(batch) = &mut self.uf2_batch else {
            return;
        };
        if results.len() != batch.in_flight.len()
            || results
                .iter()
                .any(|(_, outcome)| !matches!(outcome, UpdateOutcome::Completed))
        {
            self.set_error(Mode::Uf2, tr("firmware.uf2.batch_interrupted"));
        } else if batch.seen.len() == MAX_BATCH_VOLUMES {
            self.set_error(Mode::Uf2, tr("firmware.uf2.batch_limit"));
        } else {
            batch.completed += results.len();
            batch.in_flight.clear();
        }
    }
}
