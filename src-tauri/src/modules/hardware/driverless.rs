//! What the app measures by itself, without the service, a driver or an
//! administrator: graphics card (NVIDIA's own library), processor load and
//! clock, memory, and the free space on the drives.
//!
//! While the service runs it measures the same and more, so only the drives'
//! space is still read here.

use std::time::{Duration, Instant};

use vanta_hw_service::driverless::Driverless;
use vanta_hw_service::model::Readings;

use super::model::Volume;

/// Free space changes slowly, and asking can wake a sleeping disk.
const VOLUMES_FRESH: Duration = Duration::from_secs(60);
/// A processor's load is the difference between two looks.
const FIRST_LOOK: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct LocalSensors {
    sensors: Option<Driverless>,
    volumes: Option<(Instant, Vec<Volume>)>,
}

impl LocalSensors {
    pub fn read(&mut self) -> Readings {
        let sensors = self.sensors.get_or_insert_with(|| {
            let mut sensors = Driverless::new();
            sensors.read();
            std::thread::sleep(FIRST_LOOK);
            sensors
        });
        sensors.read()
    }

    /// Lets go of the graphics library while the service measures.
    pub fn rest(&mut self) {
        self.sensors = None;
    }

    pub fn volumes(&mut self) -> Vec<Volume> {
        match &self.volumes {
            Some((read_at, volumes)) if read_at.elapsed() < VOLUMES_FRESH => volumes.clone(),
            _ => {
                let volumes = read_volumes();
                self.volumes = Some((Instant::now(), volumes.clone()));
                volumes
            }
        }
    }
}

fn read_volumes() -> Vec<Volume> {
    let refresh = sysinfo::DiskRefreshKind::nothing().with_storage();
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list_specifics(refresh) else { return Vec::new() };
    let mut volumes: Vec<Volume> = disks
        .iter()
        .filter(|disk| !disk.is_removable() && disk.total_space() > 0)
        .map(|disk| Volume { mount: disk.mount_point().to_string_lossy().into_owned(), total_bytes: disk.total_space(), free_bytes: disk.available_space() })
        .filter(|volume| volume.mount.len() <= 3) // a letter, not a folder another drive is mounted in
        .collect();
    volumes.sort_by(|a, b| a.mount.cmp(&b.mount));
    volumes.dedup_by(|a, b| a.mount == b.mount);
    volumes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read only, as a standard user. Says nothing about one certain computer.
    #[test]
    fn every_computer_shows_something_without_a_service() {
        let mut local = LocalSensors::default();
        let readings = local.read();
        assert!(!readings.cpu.name.is_empty() && readings.cpu.load_percent.is_some() && readings.memory.total_bytes > 0);
        assert!(readings.fans.is_empty() && readings.cpu.temp_c.is_none(), "those need the service");
        let volumes = local.volumes();
        assert!(volumes.iter().any(|v| v.mount.starts_with("C:")) && volumes.iter().all(|v| v.free_bytes <= v.total_bytes));
        local.rest();
        assert!(local.sensors.is_none());
    }
}
