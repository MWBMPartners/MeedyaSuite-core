// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! `composition-mp4-save` alone must let an app name everything the save
//! takes. Run with `--no-default-features --features composition-mp4-save`.
#![cfg(feature = "composition-mp4-save")]

use meedya_core::composition::mp4_save::save_mp4_layout;
use meedya_core::composition::output_plan::OutputPlan;
use meedya_core::composition::VideoPresentation;
use meedya_core::metadata::{PendingRetry, SaveSettings};

#[test]
fn the_save_and_its_settings_can_be_named() {
    type Save = fn(
        &std::path::Path,
        &VideoPresentation,
        &OutputPlan,
        &SaveSettings<'_>,
        Option<&PendingRetry>,
    ) -> Result<
        meedya_core::composition::mp4_save::Mp4SaveOutcome,
        meedya_core::composition::mp4_save::Mp4SaveError,
    >;
    let _: Save = save_mp4_layout;
}
