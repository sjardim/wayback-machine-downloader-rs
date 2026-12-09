//! Property tests for the pure helpers.

use std::path::{Component, Path};

use proptest::prelude::*;
use wayback_machine_downloader::file_id::file_id_from_url;
use wayback_machine_downloader::local_path::local_target;
use wayback_machine_downloader::tidy_bytes::tidy_bytes;

proptest! {
    #[test]
    fn valid_utf8_is_returned_unchanged(text in "\\PC*") {
        prop_assert_eq!(tidy_bytes(text.as_bytes()), Some(text));
    }

    #[test]
    fn tidy_bytes_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
        let _ = tidy_bytes(&bytes);
    }

    #[test]
    fn local_target_never_leaves_root(file_id in "[a-zA-Z0-9./\\\\:% ]{0,24}", escape in any::<bool>()) {
        if let Ok(target) = local_target(Path::new("root"), &file_id, "http://a.com/x", escape) {
            prop_assert!(target.file.starts_with("root"));
            prop_assert!(target.file.components().all(|part| matches!(part, Component::Normal(_))));
        }
    }

    #[test]
    fn file_id_never_panics(url in "\\PC{0,48}") {
        let _ = file_id_from_url(&url);
    }
}
