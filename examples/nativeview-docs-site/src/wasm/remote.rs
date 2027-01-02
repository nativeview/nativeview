//! On-demand browser fetchers for SSG-native binary pages (`pages/<slug>.<h>.nv-page`) and
//! binary datasets (`data/progress.<h>.nv-data`, `data/benchmarks.<h>.nv-data`).

use super::DocsWebSession;
use super::fetch::SiteFile;

/// Parsed content-hashed relative URLs for `data/progress.<h>.nv-data` and
/// `data/benchmarks.<h>.nv-data`.
#[derive(Debug, Default, Clone)]
pub(super) struct DataAssetPaths {
    pub progress: Option<String>,
    pub benchmarks: Option<String>,
}

pub(super) fn parse_data_srcs(raw: Option<&str>) -> DataAssetPaths {
    let mut paths = DataAssetPaths::default();
    let Some(raw) = raw else {
        return paths;
    };
    for pair in raw.split(';') {
        if let Some((k, v)) = pair.split_once('=') {
            let v = v.trim();
            if v.is_empty() {
                continue;
            }
            match k.trim() {
                "progress" => paths.progress = Some(v.to_owned()),
                "benchmarks" => paths.benchmarks = Some(v.to_owned()),
                _ => {}
            }
        }
    }
    paths
}

/// Loads what the active route needs: its page (`pages/*.nv-page`) and its binary dataset
/// (`data/progress.*.nv-data`, `data/benchmarks.*.nv-data`).
pub(super) fn sync_remote_assets(session: &DocsWebSession) {
    let missing_page = session.host.state_handle().read_with(|s| {
        let is_missing = !s.is_current_page_loaded() && s.page_load().is_wanted();
        is_missing.then(|| s.remote_page_asset_path(s.active_route.as_str()).map(str::to_owned)).flatten()
    });
    if let Some(path) = missing_page.flatten() {
        session.fetches.forget(&path);
        session.load(SiteFile {
            path,
            install: |host, bytes| match host.state_handle().install_remote_page_bytes(bytes) {
                Some(Err(err)) => Err(err.to_string()),
                Some(Ok(false)) => Err("it is not a page of this site".to_owned()),
                Some(Ok(true)) | None => Ok(()),
            },
            on_failure: Some(|host, path, error| {
                host.state_handle().write_with(|s| s.fail_remote_page(path, error));
            }),
        });
    }

    let route = session.last_route.trim_end_matches('/');
    let shows = |page: &str| route.is_empty() || route == page;
    if shows("/progress")
        && !crate::progress::data::is_progress_dataset_loaded()
        && let Some(path) = session.data_paths.progress.clone()
    {
        session.load(SiteFile {
            path,
            install: |_, bytes| {
                crate::progress::data::install_progress_dataset_bytes(bytes).map_err(|e| e.to_string())
            },
            on_failure: None,
        });
    }
    if shows("/benchmarks")
        && !crate::benchmarks::data::is_benchmarks_dataset_loaded()
        && let Some(path) = session.data_paths.benchmarks.clone()
    {
        session.load(SiteFile {
            path,
            install: |_, bytes| {
                crate::benchmarks::data::install_benchmarks_dataset_bytes(bytes).map_err(|e| e.to_string())
            },
            on_failure: None,
        });
    }
}
