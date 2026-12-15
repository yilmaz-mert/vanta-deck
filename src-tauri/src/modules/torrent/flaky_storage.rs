//! Test only: a drive that is full after a given number of bytes, in front
//! of librqbit's own file storage. Writes then fail with the error Windows
//! gives (`ERROR_DISK_FULL`) until [`FullDrive::make_room`].

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use librqbit::storage::filesystem::FilesystemStorageFactory;
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{ManagedTorrentShared, TorrentMetadata};

const ERROR_DISK_FULL: i32 = 112;

#[derive(Clone)]
pub struct FullDrive {
    /// Bytes that still fit.
    room: Arc<AtomicU64>,
}

impl FullDrive {
    pub fn with_room(bytes: u64) -> Self {
        Self { room: Arc::new(AtomicU64::new(bytes)) }
    }

    pub fn make_room(&self) {
        self.room.store(u64::MAX, Ordering::SeqCst);
    }
}

impl StorageFactory for FullDrive {
    type Storage = OnFullDrive;

    fn create(&self, shared: &ManagedTorrentShared, metadata: &TorrentMetadata) -> anyhow::Result<OnFullDrive> {
        let files = FilesystemStorageFactory::default().boxed().create(shared, metadata)?;
        Ok(OnFullDrive { files, room: self.room.clone() })
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

pub struct OnFullDrive {
    files: Box<dyn TorrentStorage>,
    room: Arc<AtomicU64>,
}

impl TorrentStorage for OnFullDrive {
    fn init(&mut self, shared: &ManagedTorrentShared, metadata: &TorrentMetadata) -> anyhow::Result<()> {
        self.files.init(shared, metadata)
    }

    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        self.files.pread_exact(file_id, offset, buf)
    }

    /// `pwrite_all_vectored` keeps its default, which comes through here.
    fn pwrite_all(&self, file_id: usize, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        let fits = |room: u64| (room >= buf.len() as u64).then(|| if room == u64::MAX { room } else { room - buf.len() as u64 });
        if self.room.fetch_update(Ordering::SeqCst, Ordering::SeqCst, fits).is_err() {
            return Err(io::Error::from_raw_os_error(ERROR_DISK_FULL).into());
        }
        self.files.pwrite_all(file_id, offset, buf)
    }

    fn remove_file(&self, file_id: usize, filename: &Path) -> anyhow::Result<()> {
        self.files.remove_file(file_id, filename)
    }

    fn remove_directory_if_empty(&self, path: &Path) -> anyhow::Result<()> {
        self.files.remove_directory_if_empty(path)
    }

    fn ensure_file_length(&self, file_id: usize, length: u64) -> anyhow::Result<()> {
        self.files.ensure_file_length(file_id, length)
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        Ok(Box::new(Self { files: self.files.take()?, room: self.room.clone() }))
    }
}
