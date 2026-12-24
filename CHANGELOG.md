# Changelog

[简体中文](CHANGELOG.zh-CN.md)

All notable changes to SlimeNRF Helper are documented in this file.

The format follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/).
Version numbers follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.7.6] - 2026-12-24

### Changed

- Updated board catalog mappings for firmware release `261223` and bootloader release `0.11.4-slimenrf`: added `nini_slimevr_uf2/nrf52833` (`NiNi_SlimeVR_Tracker.uf2`) and `nini_slimevr_uf2/nrf52833/LSM` (`NiNi_SlimeVR_Tracker_LSM.uf2`) under `application_targets`, kept `nini-mag-tracker` (`NiNi_SlimeVR_MAG_Tracker.uf2`) as a historical alias without a `261223` default, and set the default `SlimeNRF_Dawn_Tracker_Receiver_2.uf2` asset on `dawnrx_2_uf2/nrf52833`.

### Fixed

- Temperature calibration analysis now parses both the compact `tcal dump` output format in newer tracker firmware (`T-Cal dump (<n> pts):`, `Idx | Temp(C) | ...`, `Total: <n>`, and `No T-Cal points`) and the legacy verbose format, while ignoring unrelated pipe-delimited console lines before the dump header and optional leading UTF-8 BOMs.

## [0.7.5] - 2026-12-21

### Added

- Wireless ESB/HID OTA now supports updating the Adafruit UF2 bootloader on compatible nRF52 devices (`Application firmware` / `Bootloader firmware` selector in the wireless firmware step, independent of the wired UF2 page).
- Wireless `FW_INFO` queries parse and display the optional tagged UF2 bootloader version carried in chunk 5 (`0xB1`), while remaining compatible with legacy 66-byte devices.
- Bootloader OTA validates nosd UF2 and Intel HEX images (vectors, UICR, CF2 chip layout, and single embedded `Board-ID`), resolves target board mappings, suppresses automatic defaults, and always requires explicit confirmation with the bootloader risk notice even when minimal confirmation is enabled.

### Changed

- Wireless device cards and firmware group rows now always display the reported UF2 bootloader version as soon as device information is queried, without requiring Advanced features or advancing to the version-mapping step; the mapping step also displays the target bootloader image summary alongside installed versions.
- Wired UF2 and OpenDFU pages now surface recognized board names, MCU/recognition badges, and `INFO_UF2.TXT` bootloader versions on drive cards (with select-all/clear for multiple drives), prioritize ready `Open DFU Bootloader` serial ports with USB metadata, deduplicate and group matched presets with role/source badges and an expandable catalog browser, show selected firmware and compatibility status inline, and improve online release browsing with one-click filter clearing and loaded-file indicators.

### Fixed

- Online firmware board filtering in Holyiot / OpenDFU mode now matches configured OpenDFU targets instead of hiding all remote files while "Only matching boards" is enabled.

## [0.7.4] - 2026-12-14

### Changed

- A separate UF2 batch review replaces the auto-copy checkbox. Confirm once to write the same image to selected drives and then automatically to new drives with the same catalog Board-ID. Ordinary updates write only to selected drives and no longer leave drive selection or serial DFU locked afterward.
- Select UF2 drives by clicking their rows, review the firmware and start the update on the left. The firmware list scrolls independently on the right, keeping the confirmation controls clear of long lists.

### Fixed

- UF2 firmware lists keep application and bootloader files separate even with minimal confirmation enabled. Switching categories clears the previous file selection.
- Fixed a false board mismatch for the ProMicro bootloader updater. The review no longer lists application wiring variants as separate bootloader targets.

## [0.7.3] - 2026-12-01

### Added

- Choose the interface language directly from Home or Settings. The default **Follow system** option uses a matching translation or falls back to English. Choose a language by its native name to pin it, or return to **Follow system** at any time.
- Translators can generate a catalog from English, check it for missing entries and placeholder mismatches, and add new entries without replacing existing translations.

### Fixed

- If a wireless tracker batch hits a `BEGIN` error (`0x10`, detail `0`), Helper stops the batch without sending firmware data and cancels each tracker it tried to start. If the cancellation requests are submitted successfully, Helper waits 10 seconds before continuing with later batches on the same receiver.

## [0.7.2] - 2026-11-29

### Fixed

- Wireless firmware-info queries give each tracker up to 10 seconds to start replying, allowing time to switch back from relay mode. Helper resends only until the reply starts; the receiver's own USB timeout is unchanged.
- An unanswered tracker start request is retried up to twice. A late admission gets a full confirmation window. An ambiguous start error is no longer reported as a definite firmware refusal, and no firmware data is sent to a batch whose admission is uncertain.

## [0.7.1] - 2026-11-28

### Added

- Linux ARM64 (`aarch64`) joins native CI and standard releases with its own no-firmware AppImage, alongside the existing Linux x64 AppImage.

### Changed

- Release builds use ThinLTO instead of fat LTO.
- Windows x64 packaging, CI, and new releases ship the uncompressed executable under the existing filename. For local packaging only, `package.ps1 -Upx` writes a separate `-upx.exe` file.
- The online firmware picker shows matching boards by default. Switching between tracker models in an ESB OTA session keeps the open version and filters its files for the new group without querying GitHub again.

### Fixed

- Wireless tracker updates explain when the receiver requires a healthy direct radio link. Helper waits two seconds between tracker batches and withholds firmware data if a batch member's start is unconfirmed.
- Receiver updates now count as complete when the receiver accepts activation and then answers a fresh firmware-info query, even if it does not send a final `COMPLETE`.
- **Latest available** opens the newest usable release or CI build with its file list, without a second request for the same files.
- Wireless firmware-info refreshes skip trackers that replied successfully in the last 30 seconds and keep their information visible while newly online trackers are queried.
- When an application update is available, Settings renders its release notes as Markdown instead of showing the formatting characters.

## [0.7.0] - 2026-11-27

### Added

- Command cards for 261127 peer relay: read status on a directly connected tracker or receiver; use the receiver to inspect diagnostics, switch modes, configure the persistent layout and test direct-link packet loss.

### Changed

- macOS joins the standard release downloads. Each new release includes separate no-firmware DMGs for Apple Silicon (`arm64`) and Intel (`x64`), alongside the Windows executable and Linux AppImage.
- macOS now opens receiver HID exclusively, including for passive listening, to reduce interference during ESB OTA. Quit Helper before using receiver HID in another app. The separate serial interface is unaffected.
- On macOS, Device setup explains when another client holds the receiver HID interface exclusively. It shows the process when macOS identifies the holder.

### Fixed

- Prevent a macOS crash when a USB HID device reappears, including after wireless OTA. Device discovery and opens now use the same long-lived HID manager thread.

## [0.6.0] - 2026-11-27

### Added

- Try the **macOS preview** on macOS 15 or later. Choose the no-firmware DMG marked `preview` for Apple Silicon (`arm64`) or Intel (`x64`). The app is ad hoc signed, not notarized; hardware compatibility has not been verified. [Feedback is welcome](https://github.com/jitingcn/SlimeNRF-Helper/issues): include your Mac model, macOS version and what worked or failed.
- Map the 261120 Aero Tracker Ultra application to its exact UF2 Board-ID and OTA target.
- Local Windows firmware packages can show the bundled application firmware tag in the window title and About without changing the app's update version.

### Changed

- Source builds now require Rust 1.100. Native development, CI, and Flatpak builds use Rust 1.100.0.
- Update the desktop UI to GPUI Kit 0.11.0 and GPUI Fast 0.1.19. Text fields now end IME composition when they lose focus, and Tab can focus the first control when none is selected.
- Offer separate wired UF2 choices for original and new XIAO nRF52840 tracker wiring. Neither choice is assigned automatically over OTA because both builds report the same target.
- Use the published 261120 filenames for Kawazu and Dawn Mini. Keep DawnRX-2 available for matching CI and local files, with no bundled default for this release.

### Fixed

- ESB OTA sends cleanup ABORT only to unfinished targets whose BEGIN write was attempted. It skips tracker slots whose RF identity changed and still cleans up unaffected trackers. Only an attempted tracker ABORT write delays later wireless batches; failed transfers are not retried.

## [0.5.0] - 2026-11-17

### Added

- Assign several local OTA firmware files in one drop or multi-file selection across mixed tracker models and receivers. Only unique exact board/profile, role and format matches are applied; unmatched, conflicting or invalid files are reported without changing unrelated assignments or starting an update.
- Optional minimal firmware confirmation: matching firmware can start without a redundant final confirmation. Unknown or conflicting filename-derived board, role or profile hints require explicit compatibility-risk confirmation; image validity, MCU/address limits, device identity and exclusive ownership remain enforced. The setting is off by default.

### Changed

- Update the GUI framework to GPUI Kit 0.10.0 and GPUI Fast 0.1.16, retaining gpui-pre 0.3.12. This incorporates upstream grapheme-aware input, IME positioning, text-selection, keyboard navigation, accessibility, tooltip and native-window fixes.
- Internal: the terminal uses the framework's blanket element conversion and lost-mouse-release handling instead of duplicate application workarounds.

### Fixed

- Recognize common download/copy suffixes, including repeated numeric brackets and English or Chinese copy labels, consistently for application and bootloader firmware. Holyiot/OpenDFU, UF2 and ESB keep board, profile, role, format and content checks; original source names and hashes are retained.
- Keep copied MCUboot archive labels in the correct firmware filters, and write nested CI UF2 members using a plain destination filename while preserving the original member path and provenance.

## [0.4.6] - 2026-11-11

### Changed

- Update the GUI framework to GPUI Kit 0.9.1, GPUI Fast 0.1.14, and gpui-pre support crates 0.3.12, incorporating upstream retained-view rendering, text input and selection, scrolling, accessibility, and native window fixes.
- Tagged CI builds now publish stable GitHub releases instead of prereleases.

## [0.4.5] - 2026-11-03

### Changed

- Update the GUI framework to GPUI Kit 0.9.0, GPUI Fast 0.1.13, and gpui-pre support crates 0.3.11, incorporating upstream text-selection/layout cleanup, menu accessibility, Windows renderer recovery, and font lookup fixes.
- The updated Apple renderer requires macOS 12 or newer and macOS SDK 26 for native builds; macOS acceptance remains separate.

### Fixed

- Automatic checks now show a persistent, dismissible update notification on the current page when a newer version is available, instead of leaving the result invisible outside About. **View update…** opens the details; detection does not navigate, download, or install.

## [0.4.4] - 2026-11-02

### Fixed

- Local UF2 bootloader images with an unrecognized board classification can reach explicit risk confirmation when target MCU and content checks pass, instead of being rejected before review. Known conflicts and unknown remote images remain blocked; the review preserves the unknown-board warning. Dawn Mini now includes its explicit nRF52833 bootloader MCU metadata.

## [0.4.3] - 2026-10-30

### Fixed

- Wireless-update tracker cards keep their address and firmware details on the enclosing card background instead of showing a mismatched inner fill when selected.

## [0.4.2] - 2026-10-30

### Added

- Raw capture previews show the latest valid raw acceleration magnitude in g, separately from the X/Y/Z components; missing observations are not treated as zero.

### Fixed

- Capture plots distinguish signed Y-axis ticks from sensor readings and clarify acceleration, dimensionless gyro-integral quaternion, angular-rate, and magnetic-field component units and meanings.

## [0.4.1] - 2026-10-30

### Fixed

- CDC raw recording initializes the receiver's command console before START, avoiding an endless wait for samples on firmware that initializes the data interface only after the console opens. Existing terminal connections are reused; otherwise the console is opened temporarily and released before recording starts.

## [0.4.0] - 2026-10-30

### Changed

- Internal application source is organized by capability, colocating models, services, views and tests. Workbench-owned adapters remain explicit application orchestration; standalone replay and analysis-window owners retain their own state and completion handling. This is an ownership refactor, not a measured performance improvement.
- Device-command continuation and background completion handling no longer depend on rendering or the active page. HID presentation is initialized through explicit page activation, and replay preset menus prepare their snapshots only when opened.

### Fixed

- Command/history tabs, firmware source choices and capture source cards support semantic keyboard activation as well as pointer input. OTA Retry no longer also changes tracker selection.
- Playback-speed changes account for elapsed time at the previous speed before applying the new value, keeping keyboard and menu changes consistent without restarting an unchanged speed.
- UF2 preset controls retain their identity when device lists reorder, and distinct named variants sharing a firmware resource remain independently keyboard-accessible, without changing volume or device authorization checks.

## [0.3.2] - 2026-10-29

### Fixed

- Fixed a stack-overflow crash in Windows debug builds when connecting serial terminals or displaying controls for multiple connected ports.

## [0.3.1] - 2026-10-29

### Changed

- Source builds now require Rust 1.99 or newer, aligning the declared minimum with the pinned development toolchain's minor release.
- Tracker-card temperatures sit below TPS at the right of the hardware ID row. Compact plug and full-battery icons stay beside the tighter battery reading. In narrow cards, the battery reading truncates instead of wrapping online and selection states; hover shows the complete reading and firmware-state explanations.

### Fixed

- Windows portable updates rename official versioned executables to the new release's filename while preserving custom names and refusing destination collisions. This takes effect when updating from a version containing the fix.

## [0.3.0] - 2026-10-29

### Added

- Command-list search matches command text, names, and descriptions in the current language.
- Both wired and wireless online firmware lists support filename and variant search without changing selected firmware.

### Changed

- UF2 and OpenDFU updates show a graphical progress bar, transferred bytes, and percentage; unknown totals remain indeterminate, and 100% waits for the final operation result.
- Receiver self-update uses a three-second activation-observation budget instead of a prolonged reconnect wait. Missing confirmation ends with **Transfer complete; activation not confirmed**, preserving the available diagnostic evidence.
- Tracker cards place TPS at the upper right and combine battery percentage and voltage below, alongside temperature and firmware-reported power/full indicators. Compact layouts wrap the readings, with hover explanations for encoded telemetry.

### Fixed

- Wireless firmware-information query failures appear only on the affected device card, without duplicate warnings in the top results area.
- Builds from the exact matching release tag display the version without a commit hash, including prereleases. Development builds and modified local release checkouts retain their build identity.

## [0.2.0] - 2026-10-28

### Added

- A debug-only developer gallery with isolated synthetic controls and terminal scenes, plus documented device diagnosis and native UI smoke workflows.
- Terminal tabs can filter displayed lines by log level while retaining untagged command output; Copy all and log export remain unfiltered.
- The mouse wheel can switch log levels over the terminal filter control and recall command history over the input without sending commands.
- All platforms can check GitHub releases and open a newer version's release page. Official Windows portable builds can also download a matching integrity-verified update and restart to install it. Stable and prerelease channels are selectable; automatic checks do not download or install updates.

### Changed

- RSSI analysis uses a bar chart with an automatically scaled dBm axis, subtle **No sample** markers, and immediate hover details. Actual channel positions and current/recommended markers are preserved. The chart fits the available window height so its explanation remains visible at normal window sizes.
- The displayed application version includes the checkout's short commit ID and marks tracked local changes as dirty; source archives fall back to the base version or a validated GitHub Actions SHA. Release versions, tags, asset names, and update comparisons remain unchanged.
- Device lists use a flatter, more compact layout with a rounded summary bar: receiver serial numbers and online/total tracker counts share a wrapping metadata row, with the redundant command-console heading and outer list border and padding removed.
- Device-list toolbar actions use compact icon buttons with localized hover descriptions.
- Direct tracker commands now show the **Information** group first; the remaining command groups keep their existing order.
- The terminal Send button uses a larger return-key icon button aligned with the command input. Send all appears directly below it in the existing lower toolbar only when multiple eligible command ports are connected, without reserving extra vertical space.
- Selected terminal text is copied with keyboard shortcuts instead of a separate toolbar button.
- The root is now a virtual Cargo workspace, with the desktop application's source and build support in `crates/app` alongside the existing recording core. Root development commands and resource path semantics are unchanged.
- The terminal model and firmware-image parsing and content validation are isolated in internal workspace libraries. GUI presentation, hardware access, device authorization, and application build resources remain in the desktop app; the new libraries can be built and tested independently of its build script. This is an internal boundary change, not a new user-facing feature.
- Developer test scripts use cargo-nextest, with doctests available as a separate action; quality scripts run both. Windows MSVC builds use the Rust toolchain's bundled LLD linker, and Linux builds can opt into mold.
- Release builds use optimization level 2, fat LTO, one codegen unit, and symbol stripping.
- Main, license notices, RSSI analysis, and temperature calibration analysis windows now use theme-aware GPUI Kit title bars instead of system title-bar styling, while preserving window controls and shutdown cleanup.
- Application builds, development checks, packaging, CI, and the independent firmware oracle no longer require Python. One internal Rust tools package shares the frozen-input notice renderer with application builds; its maintenance CLI remains separate from the desktop runtime.
- Repeated Windows build-environment setup no longer accumulates static-CRT flags or Visual Studio tool and compiler search paths, avoiding unnecessary Cargo cache invalidation from nested developer terminals.
- Debug builds, runs, and tests can continue when license notices need review, with a Cargo warning and a pending-review message in the copyright page instead of a stale inventory. Release builds and packaging still require current reviewed notices.
- Windows packaging and CI now publish only the UPX-compressed executable under the normal filename, without a separate uncompressed download or `-upx` suffix. Compression uses `--best --lzma` instead of exhaustive `--ultra-brute` search.

### Fixed

- Moving the pointer after moving or resizing the window no longer unexpectedly selects terminal text; an existing selection is preserved.
- Resuming terminal Follow immediately shows the latest line even without new output, while preserving deliberate scrolling and selection.
- Tracker cards retain equal widths at fractional display scaling, and their content no longer shifts when activity changes.
- Settings navigation remains scrollable and keyboard-accessible when the available window height is reduced or interface text is enlarged.
- Settings and other scrollable pages keep scrollbar tracks and pointer hit areas fixed to their viewports, so thumb positions and drag ranges remain aligned with the visible content.

## [0.1.1] - 2026-10-26

### Added

- Project repository links in the **About** section of **Settings** for SlimeNRF Helper, the receiver firmware, the tracker firmware, and the bootloader.
- CI packaging and prerelease automation for separate normal and UPX-compressed Windows x64 executables and a Linux x64 AppImage, all without bundled firmware.

### Changed

- License notices are generated during application compilation and package staging instead of tracked as a generated source file. Application builds, checks, tests, editor analysis, and packaging now require Python 3.11+; running the application and building only the recording core do not.

### Fixed

- Existing terminal text now follows dark and light theme changes for default and basic ANSI colors. Extended indexed colors and RGB colors retain their specified values.
- Windows UPX packaging no longer passes the unsupported `--exact` option. Maximum compression remains enabled.

## [0.1.0]

Initial standalone application version, documented from the repository's initial source snapshot.

### Added

- Receiver and tracker discovery, independent serial sessions, tabbed terminals, command history, log export, and confirmation for destructive device commands.
- UF2, OpenDFU, receiver-based ESB OTA, and advanced legacy BLE DFU updates, with local, bundled, and supported remote firmware sources.
- HID diagnostics, raw sensor capture, offline VQF analysis, synchronized plots, and an orientation preview.
- Gyroscope calibration guides, temperature calibration analysis with SVG export, and RSSI channel analysis.
- English and Simplified Chinese interfaces, light and dark themes, and Windows and Linux packaging with full-firmware and no-firmware build modes.

[Unreleased]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.7.6...HEAD
[0.7.6]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.7.5...v0.7.6
[0.7.5]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.7.4...v0.7.5
[0.7.4]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.7.3...v0.7.4
[0.7.3]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.7.2...v0.7.3
[0.7.2]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.7.1...v0.7.2
[0.7.1]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.4.6...v0.5.0
[0.4.6]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.4.5...v0.4.6
[0.4.5]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.4.4...v0.4.5
[0.4.4]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.4.3...v0.4.4
[0.4.3]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.4.2...v0.4.3
[0.4.2]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.4.1...v0.4.2
[0.4.1]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.3.2...v0.4.0
[0.3.2]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/jitingcn/SlimeNRF-Helper/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/jitingcn/SlimeNRF-Helper/releases/tag/v0.1.1
[0.1.0]: https://github.com/jitingcn/SlimeNRF-Helper/tree/c1534d42a08b71e2bf9acdf0c33892766493080e
