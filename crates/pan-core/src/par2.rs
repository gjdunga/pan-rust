//! PAR2 verify, repair, and create.
//!
//! Uses `par2rs` 0.4.1 (ADR 0017). This module finds PAR2 sets in a download
//! directory, verifies protected files, repairs damaged or missing parts, and
//! creates new recovery sets.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use par2_rs::{Par2Creator, Par2Error as RsPar2Error, Par2Repairer, VolumeScheme};

/// The error for PAR2 operations.
#[derive(Debug)]
pub enum Par2Error {
    /// Error from the underlying PAR2 engine.
    Engine(RsPar2Error),
    /// Invalid input or output path.
    InvalidInput(String),
}

impl fmt::Display for Par2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Par2Error::Engine(err) => write!(f, "PAR2 error: {err}"),
            Par2Error::InvalidInput(text) => write!(f, "invalid PAR2 input: {text}"),
        }
    }
}

impl std::error::Error for Par2Error {}

impl From<RsPar2Error> for Par2Error {
    fn from(value: RsPar2Error) -> Self {
        Par2Error::Engine(value)
    }
}

impl From<std::io::Error> for Par2Error {
    fn from(value: std::io::Error) -> Self {
        Par2Error::Engine(RsPar2Error::Io(value))
    }
}

/// The state of one PAR2 check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Par2State {
    /// Every protected file matched its PAR2 checksums.
    Clean,
    /// Files are damaged or incomplete and need repair.
    Damaged,
    /// Repair ran and the files are correct again.
    Repaired,
}

/// The result of a PAR2 operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Par2Report {
    /// The PAR2 index file that was checked.
    pub index: PathBuf,
    /// The state after the operation.
    pub state: Par2State,
}

/// Make one PAR2 set for upload. Returns the generated `.par2` files.
///
/// `redundancy_percent` is the recovery data percentage. `output` must end in
/// `.par2`.
pub fn create_par2(
    inputs: &[PathBuf],
    output: &Path,
    redundancy_percent: f32,
) -> Result<Vec<PathBuf>, Par2Error> {
    if inputs.is_empty() {
        return Err(Par2Error::InvalidInput(
            "no input files for PAR2 set".to_string(),
        ));
    }
    if output.extension().and_then(|e| e.to_str()) != Some("par2") {
        return Err(Par2Error::InvalidInput(format!(
            "output name must end in .par2: {}",
            output.display()
        )));
    }
    if !redundancy_percent.is_finite() || !(0.0..=100.0).contains(&redundancy_percent) {
        return Err(Par2Error::InvalidInput(format!(
            "redundancy percentage is out of range: {redundancy_percent}"
        )));
    }
    let creator = Par2Creator::new(inputs.to_vec())?
        .with_redundancy(redundancy_percent)?
        .with_output_path(output.to_path_buf())
        .with_volume_scheme(VolumeScheme::Exponential);
    let files = creator.create()?;
    Ok(files)
}

/// Find the PAR2 index file in a directory. Returns `None` when the directory
/// has no `.par2` files. A file whose name does not contain `.vol` is preferred.
pub fn find_par2_index(dir: &Path) -> std::io::Result<Option<PathBuf>> {
    let mut candidates = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_par2 = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("par2"));
        if is_par2 {
            candidates.push(path);
        }
    }
    candidates.sort();
    let index = candidates
        .iter()
        .find(|path| {
            !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.to_ascii_lowercase().contains(".vol"))
        })
        .or_else(|| candidates.first())
        .cloned();
    Ok(index)
}

/// Verify a PAR2 set without changing any protected file.
pub fn verify_par2(index: &Path) -> Result<Par2Report, Par2Error> {
    verify_par2_with_cancel(index, None)
}

/// Verify a PAR2 set with an optional cancellation flag.
pub fn verify_par2_with_cancel(
    index: &Path,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<Par2Report, Par2Error> {
    let repairer = Par2Repairer::new(index)?;
    match repairer.repair_with_callbacks_cancellable(false, false, None, None, cancel) {
        Ok(()) => Ok(Par2Report {
            index: index.to_path_buf(),
            state: Par2State::Clean,
        }),
        // A verify-only call reports damaged files as a repair error.
        Err(RsPar2Error::RepairFailed(_)) => Ok(Par2Report {
            index: index.to_path_buf(),
            state: Par2State::Damaged,
        }),
        Err(err) => Err(err.into()),
    }
}

/// Verify a PAR2 set, then repair it when damaged or incomplete.
pub fn repair_par2(index: &Path) -> Result<Par2Report, Par2Error> {
    repair_par2_with_cancel(index, None)
}

/// Repair a PAR2 set with an optional cancellation flag.
pub fn repair_par2_with_cancel(
    index: &Path,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<Par2Report, Par2Error> {
    let initial = verify_par2_with_cancel(index, cancel.clone())?;
    if initial.state == Par2State::Clean {
        return Ok(initial);
    }
    if cancel
        .as_deref()
        .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
    {
        return Err(Par2Error::Engine(RsPar2Error::Cancelled));
    }
    let repairer = Par2Repairer::new(index)?;
    repairer.repair_with_callbacks_cancellable(true, false, None, None, cancel)?;
    Ok(Par2Report {
        index: index.to_path_buf(),
        state: Par2State::Repaired,
    })
}

/// Auto-check a download directory. If PAR2 files are present, verify them and
/// repair when needed. Returns `None` when there are no PAR2 files.
pub fn auto_check(dir: &Path) -> Result<Option<Par2Report>, Par2Error> {
    auto_check_with_cancel(dir, None)
}

/// Auto-check a download directory with an optional cancellation flag.
pub fn auto_check_with_cancel(
    dir: &Path,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<Option<Par2Report>, Par2Error> {
    let Some(index) = find_par2_index(dir)? else {
        return Ok(None);
    };
    Ok(Some(repair_par2_with_cancel(&index, cancel)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "pan-rs-par2-{}-{}-{}",
            name,
            std::process::id(),
            unique
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample(len: usize, seed: u8) -> Vec<u8> {
        let mut state = 0x1234_5678u64 ^ u64::from(seed);
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            out.extend_from_slice(&state.to_le_bytes());
        }
        out.truncate(len);
        out
    }

    #[test]
    fn verify_good_create_and_auto_check() {
        let dir = temp_dir("good");
        let a = dir.join("a.bin");
        let b = dir.join("b.bin");
        let a_data = sample(1_000_000, 1);
        let b_data = sample(1_500_000, 2);
        fs::write(&a, &a_data).unwrap();
        fs::write(&b, &b_data).unwrap();

        let index = dir.join("set.par2");
        let created = create_par2(&[a.clone(), b.clone()], &index, 10.0).unwrap();
        assert!(created.iter().any(|path| path == &index));
        assert!(index.is_file());

        assert_eq!(
            find_par2_index(&dir).unwrap().as_deref(),
            Some(index.as_path())
        );
        let report = verify_par2(&index).unwrap();
        assert_eq!(report.state, Par2State::Clean);
        assert_eq!(
            auto_check(&dir).unwrap(),
            Some(Par2Report {
                index: index.clone(),
                state: Par2State::Clean
            })
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_damaged_then_repair() {
        let dir = temp_dir("repair");
        let a = dir.join("a.bin");
        let b = dir.join("b.bin");
        let a_data = sample(900_000, 3);
        let b_data = sample(1_200_000, 4);
        fs::write(&a, &a_data).unwrap();
        fs::write(&b, &b_data).unwrap();
        let index = dir.join("set.par2");
        create_par2(&[a.clone(), b.clone()], &index, 10.0).unwrap();

        // Damage part of a and truncate b.
        let mut damaged_a = a_data.clone();
        for byte in &mut damaged_a[50_000..51_000] {
            *byte ^= 0xA5;
        }
        fs::write(&a, &damaged_a).unwrap();
        fs::write(&b, &b_data[..b_data.len() - 1024]).unwrap();

        let report = verify_par2(&index).unwrap();
        assert_eq!(report.state, Par2State::Damaged);
        // Verify must not change the files.
        assert_eq!(fs::read(&a).unwrap(), damaged_a);

        let report = repair_par2(&index).unwrap();
        assert_eq!(report.state, Par2State::Repaired);
        assert_eq!(fs::read(&a).unwrap(), a_data);
        assert_eq!(fs::read(&b).unwrap(), b_data);
        assert_eq!(verify_par2(&index).unwrap().state, Par2State::Clean);

        // Auto-check repairs on its own.
        fs::write(&a, &damaged_a).unwrap();
        let report = auto_check(&dir).unwrap().unwrap();
        assert_eq!(report.state, Par2State::Repaired);
        assert_eq!(fs::read(&a).unwrap(), a_data);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_check_without_par2_returns_none() {
        let dir = temp_dir("none");
        fs::write(dir.join("data.bin"), b"data").unwrap();
        assert_eq!(auto_check(&dir).unwrap(), None);
        assert_eq!(find_par2_index(&dir).unwrap(), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_inputs_and_cancellation_are_errors() {
        let dir = temp_dir("bad");
        assert!(matches!(
            create_par2(&[], &dir.join("set.par2"), 10.0),
            Err(Par2Error::InvalidInput(_))
        ));
        let data = dir.join("data.bin");
        fs::write(&data, sample(100_000, 5)).unwrap();
        assert!(matches!(
            create_par2(&[data.clone()], &dir.join("set.bin"), 10.0),
            Err(Par2Error::InvalidInput(_))
        ));
        assert!(matches!(
            create_par2(&[data], &dir.join("set.par2"), 150.0),
            Err(Par2Error::InvalidInput(_))
        ));
        assert!(verify_par2(&dir.join("missing.par2")).is_err());

        let cancel = Arc::new(AtomicBool::new(true));
        let data = dir.join("data.bin");
        let index = dir.join("set.par2");
        create_par2(&[data], &index, 10.0).unwrap();
        let err = verify_par2_with_cancel(&index, Some(cancel)).unwrap_err();
        assert!(matches!(err, Par2Error::Engine(RsPar2Error::Cancelled)));
        let _ = fs::remove_dir_all(&dir);
    }
}
