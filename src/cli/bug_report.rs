use alix::{bug_report::BundleOptions, config::ProfileSelection};
use anyhow::{Context, Result};

use crate::BugReportArgs;

pub(crate) fn bug_report_cmd(args: BugReportArgs, selection: &ProfileSelection) -> Result<()> {
    let root = &selection.decks_root;
    let home = directories::BaseDirs::new().context("cannot determine the home directory")?;
    let log_paths = alix::log::log_paths()?;
    let data_folder =
        alix::token_file::data_folder().context("cannot determine the alix data directory")?;
    let tokens = alix::token_file::every_token_in(&data_folder)?;
    let bundle = alix::bug_report::write_bundle_with(&BundleOptions {
        root,
        out_dir: &args.out,
        config_files: &selection.config_files,
        log_paths: &log_paths,
        include_deck: args.include_deck.as_deref(),
        home: home.home_dir(),
        tokens: &tokens,
        now_ms: alix::time::now_ms(),
    })?;
    println!("wrote {}", bundle.path.display());
    println!("included {} files ({} bytes)", bundle.files, bundle.bytes);
    Ok(())
}
