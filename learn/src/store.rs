//! Local store: one JSONL file per month in a folder, append only, no database.
//!
//! Each line is one [`GenerationRecord`], written whole in a single write so a crash can at
//! worst leave one torn last line; reading skips lines that do not parse, or carry another
//! schema, and counts them. Files are named `generations-YYYY-MM.jsonl` after the record's
//! time (UTC), so the folder stays small per file and old months can be archived as they are.

use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use crate::mirror::Brief;
use crate::record::{GenerationRecord, SCHEMA};

pub struct Store {
    dir: PathBuf,
}

/// What a read found.
#[derive(Debug, Default)]
pub struct Loaded {
    pub records: Vec<GenerationRecord>,
    /// Lines left out: torn, not JSON, or another schema.
    pub skipped: usize,
}

impl Store {
    /// Opens (and creates) the folder.
    pub fn open(dir: impl AsRef<Path>) -> io::Result<Self> {
        fs::create_dir_all(dir.as_ref())?;
        Ok(Self { dir: dir.as_ref().to_path_buf() })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Appends a record. Refuses one with another schema.
    pub fn append(&self, record: &GenerationRecord) -> io::Result<()> {
        if record.schema != SCHEMA {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("schema {} is not {SCHEMA}", record.schema)));
        }
        let mut line = serde_json::to_string(record).map_err(io::Error::other)?;
        line.push('\n');
        let path = self.dir.join(file_name(record.created_at_ms));
        let mut f = OpenOptions::new().create(true).append(true).open(path)?;
        f.write_all(line.as_bytes())?;
        f.flush()
    }

    /// Every record, oldest file first, in file order within a file.
    pub fn load(&self) -> io::Result<Loaded> {
        let mut files: Vec<PathBuf> = fs::read_dir(&self.dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("generations-") && n.ends_with(".jsonl")))
            .collect();
        files.sort();
        let mut out = Loaded::default();
        for path in files {
            for line in BufReader::new(fs::File::open(path)?).lines() {
                let line = match line {
                    Ok(l) => l,
                    Err(_) => {
                        out.skipped += 1;
                        continue;
                    }
                };
                if line.trim().is_empty() {
                    continue;
                }
                match serde_json::from_str::<GenerationRecord>(&line) {
                    Ok(r) if r.schema == SCHEMA => out.records.push(r),
                    _ => out.skipped += 1,
                }
            }
        }
        Ok(out)
    }

    /// Records whose brief is within `max_distance` of `brief` ([`Brief::distance`]), nearest
    /// first.
    pub fn near(&self, brief: &Brief, max_distance: f64) -> io::Result<Vec<GenerationRecord>> {
        Ok(near(self.load()?.records, brief, max_distance))
    }

    /// The `n` best records near `brief`: passing ones first, then by global note.
    pub fn best(&self, brief: &Brief, max_distance: f64, n: usize) -> io::Result<Vec<GenerationRecord>> {
        Ok(best(self.near(brief, max_distance)?, n))
    }
}

/// [`Store::near`] on records in memory.
pub fn near(records: Vec<GenerationRecord>, brief: &Brief, max_distance: f64) -> Vec<GenerationRecord> {
    let mut v: Vec<(f64, GenerationRecord)> = records.into_iter().map(|r| (r.brief.distance(brief), r)).filter(|(d, _)| *d <= max_distance).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|(_, r)| r).collect()
}

/// [`Store::best`] on records in memory.
pub fn best(mut records: Vec<GenerationRecord>, n: usize) -> Vec<GenerationRecord> {
    records.sort_by(|a, b| {
        let (pa, sa) = a.verdict.rank();
        let (pb, sb) = b.verdict.rank();
        pb.cmp(&pa).then(sb.total_cmp(&sa)).then(a.created_at_ms.cmp(&b.created_at_ms))
    });
    records.truncate(n);
    records
}

/// `generations-YYYY-MM.jsonl` for a Unix time in milliseconds (UTC).
pub fn file_name(ms: u64) -> String {
    let days = (ms / 86_400_000) as i64;
    let (y, m, _) = civil_from_days(days);
    format!("generations-{y:04}-{m:02}.jsonl")
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian (Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mirror::{Material, ResultSummary, Settings};
    use crate::record::Consent;
    use crate::record::tests::sample;

    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("viaform-learn-{name}-{}-{}", std::process::id(), crate::record::now_ms()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn result(stress: f64) -> ResultSummary {
        ResultSummary { max_stress_mpa: stress, feasible: true, ..Default::default() }
    }

    #[test]
    fn month_file_names() {
        assert_eq!(file_name(0), "generations-1970-01.jsonl");
        // 2026-11-27T12:00:00Z
        assert_eq!(file_name(1_795_780_800_000), "generations-2026-11.jsonl");
        // 2024-02-29T00:00:00Z
        assert_eq!(file_name(1_709_164_800_000), "generations-2024-02.jsonl");
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    }

    #[test]
    fn append_then_load_across_months() {
        let dir = temp_dir("roundtrip");
        let s = Store::open(&dir).unwrap();
        let a = sample(Brief::default(), Settings::default(), result(50.0), 1_709_164_800_000, Consent::LocalOnly);
        let b = sample(Brief::default(), Settings { penal: 4.0, ..Settings::default() }, result(60.0), 1_795_780_800_000, Consent::pooled("v1"));
        s.append(&a).unwrap();
        s.append(&b).unwrap();
        let got = s.load().unwrap();
        assert_eq!(got.skipped, 0);
        assert_eq!(got.records, vec![a, b]);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn torn_and_foreign_lines_are_skipped() {
        let dir = temp_dir("torn");
        let s = Store::open(&dir).unwrap();
        let a = sample(Brief::default(), Settings::default(), result(50.0), 0, Consent::LocalOnly);
        s.append(&a).unwrap();
        let mut foreign = serde_json::to_value(&a).unwrap();
        foreign["schema"] = "viaform.learn/2".into();
        let path = dir.join(file_name(0));
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(f, "{foreign}").unwrap();
        write!(f, "{{\"schema\":\"viaform.learn/1\",\"id\":\"ab").unwrap();
        drop(f);
        let got = s.load().unwrap();
        assert_eq!(got.records, vec![a.clone()]);
        assert_eq!(got.skipped, 2);
        let mut bad = a;
        bad.schema = "other".into();
        assert!(s.append(&bad).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn near_and_best() {
        let dir = temp_dir("near");
        let s = Store::open(&dir).unwrap();
        let bracket = Brief { max: [60.0, 20.0, 20.0], peak_force_n: 500.0, ..Brief::default() };
        let turned = Brief { max: [20.0, 60.0, 20.0], ..bracket.clone() };
        let bigger = Brief { max: [66.0, 22.0, 20.0], ..bracket.clone() };
        let steel = Brief { max: [600.0, 200.0, 200.0], material: Material { name: "Steel".into(), e_mpa: 200_000.0, nu: 0.3, density_g_mm3: 7.85e-3, allowable_mpa: 250.0 }, ..bracket.clone() };
        assert!(bracket.distance(&turned) < 1e-12, "axis order must not matter");
        assert!(bracket.distance(&bigger) < 0.2);
        assert!(bracket.distance(&steel) > 1.0);

        // Limit 120 MPa: 130 fails, 100 passes with full stress note, 40 passes over-built.
        let at = |i: u64| 1_795_780_800_000u64 + i;
        let recs = [
            sample(bracket.clone(), Settings { volume_fraction: 0.1, ..Settings::default() }, result(130.0), at(0), Consent::LocalOnly),
            sample(bigger.clone(), Settings { volume_fraction: 0.2, ..Settings::default() }, result(100.0), at(1), Consent::LocalOnly),
            sample(turned.clone(), Settings { volume_fraction: 0.4, ..Settings::default() }, result(40.0), at(2), Consent::LocalOnly),
            sample(steel.clone(), Settings::default(), result(100.0), at(3), Consent::LocalOnly),
        ];
        for r in &recs {
            s.append(r).unwrap();
        }
        let near = s.near(&bracket, 0.5).unwrap();
        assert_eq!(near.len(), 3);
        assert!(near[0].brief.distance(&bracket) < 1e-12, "nearest first");
        assert_eq!(near[2].brief, bigger);
        let best = s.best(&bracket, 0.5, 2).unwrap();
        assert_eq!(best[0].id, recs[1].id);
        assert_eq!(best[1].id, recs[2].id);
        assert!(best.iter().all(|r| r.verdict.passed));
        fs::remove_dir_all(dir).unwrap();
    }
}
