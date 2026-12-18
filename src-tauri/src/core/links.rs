//! Link detection shared by every folder walk that moves or deletes: a
//! symbolic link, junction, mount point or other reparse point is never
//! entered, so a walk cannot leave the folder it started in, count a drive
//! twice or loop. Measuring sizes (`storage::walk`) is the one exception: it
//! enters cloud folders such as OneDrive and stops only at name surrogates.

use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// `meta` must come from `symlink_metadata` / `DirEntry::metadata` (not
/// following the link).
pub fn is_link(meta: &Metadata) -> bool {
    meta.file_type().is_symlink() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}
