//! Plan zmian na GPT. Jednostki wewnętrzne to sektory logiczne, a końce
//! przedziałów są wyłączne. Sam wybór w GUI nigdy nie zapisuje na dysku.
use crate::installer_backend::{assert_target_safe, BackendError as Error, Result};
use crate::partitioning::partition_path;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const EFI: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
const LINUX: &str = "0FC63DAF-8483-4772-8E79-3D69D8477DE4";
pub const MIN_MIB: u64 = 8192;
const ESP_MIB: u64 = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub number: u32,
    pub start: u64,
    pub size: u64,
    kind: String,
    uuid: String,
    pub fs: String,
}

impl Part {
    pub fn esp(&self) -> bool {
        self.kind == EFI && self.fs == "vfat"
    }
    pub fn linux(&self) -> bool {
        self.kind == LINUX
            && matches!(
                self.fs.as_str(),
                "" | "ext2" | "ext3" | "ext4" | "xfs" | "btrfs" | "f2fs"
            )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub disk: PathBuf,
    id: String,
    first: u64,
    end: u64,
    pub per_mib: u64,
    pub parts: Vec<Part>,
    generation: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Existing(u32),
    Free(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub table: Table,
    pub dual: bool,
    pub esp: Option<u32>,
    pub target: Target,
    pub mib: u64,
}

fn invalid() -> Error {
    Error::new("Nieprawidłowa lub niespójna tablica GPT")
}

fn read(program: &str, args: &[&str], disk: &Path) -> Result<String> {
    let out = Command::new(program)
        .env("LC_ALL", "C")
        .args(args)
        .arg(disk)
        .output()?;
    if !out.status.success() || !out.stderr.is_empty() {
        return Err(Error::new(format!(
            "{program}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    String::from_utf8(out.stdout).map_err(|_| invalid())
}

fn number(text: &str) -> Result<u64> {
    text.trim().parse().map_err(|_| invalid())
}

impl Table {
    fn parse(disk: &Path, dump: &str) -> Result<Self> {
        let header = |key: &str| {
            dump.lines()
                .find_map(|s| s.strip_prefix(key))
                .map(str::trim)
                .ok_or_else(invalid)
        };
        let sector = number(header("sector-size:")?)?;
        let id = header("label-id:")?;
        if header("label:")? != "gpt"
            || header("unit:")? != "sectors"
            || Path::new(header("device:")?) != disk
            || !matches!(sector, 512 | 4096)
            || id.is_empty()
        {
            return Err(invalid());
        }
        let mut table = Self {
            disk: disk.to_owned(),
            id: id.to_owned(),
            first: number(header("first-lba:")?)?,
            end: number(header("last-lba:")?)?
                .checked_add(1)
                .ok_or_else(invalid)?,
            per_mib: 1048576 / sector,
            parts: Vec::new(),
            generation: String::new(),
        };
        for line in dump.lines().filter(|s| s.starts_with('/')) {
            let (node, fields) = line.split_once(':').ok_or_else(invalid)?;
            let node = Path::new(node.trim());
            let n = (1..=128)
                .find(|&n| partition_path(disk, n) == node)
                .ok_or_else(invalid)?;
            // Nazwa GPT może zawierać przecinki. Czytamy wyłącznie
            // cztery początkowe pola przed nazwą.
            let mut fields = fields.split(',');
            let mut field = |key: &str| {
                fields
                    .next()
                    .and_then(|s| s.trim().strip_prefix(key))
                    .map(str::trim)
                    .ok_or_else(invalid)
            };
            let start = number(field("start=")?)?;
            let size = number(field("size=")?)?;
            let kind = field("type=")?.to_ascii_uppercase();
            let uuid = field("uuid=")?.to_ascii_uppercase();
            if size == 0
                || uuid.is_empty()
                || table.parts.iter().any(|p| p.number == n || p.uuid == uuid)
            {
                return Err(invalid());
            }
            table.parts.push(Part {
                number: n,
                start,
                size,
                kind,
                uuid,
                fs: String::new(),
            });
        }
        table.parts.sort_by_key(|p| p.start);
        let mut cursor = table.first;
        for p in &table.parts {
            if p.start < cursor {
                return Err(invalid());
            }
            cursor = p.start.checked_add(p.size).ok_or_else(invalid)?;
        }
        if table.first == 0 || cursor > table.end || table.end > u64::MAX / 4096 {
            return Err(invalid());
        }
        Ok(table)
    }

    pub fn scan(disk: &Path) -> Result<Self> {
        assert_target_safe(disk, false)?;
        let sys = Path::new("/sys/class/block").join(disk.file_name().ok_or_else(invalid)?);
        let sectors = number(&fs::read_to_string(sys.join("size"))?)?;
        let logical = number(&fs::read_to_string(sys.join("queue/logical_block_size"))?)?;
        if !matches!(logical, 512 | 4096) || sectors < 2048 * MIN_MIB {
            return Err(invalid());
        }
        let signatures = read(
            "wipefs",
            &["--no-act", "--noheadings", "--output", "TYPE"],
            disk,
        )?;
        let mut table = if signatures.trim().is_empty() {
            Self {
                disk: disk.to_owned(),
                id: String::new(),
                first: 1048576 / logical,
                end: sectors / (logical / 512) - 34,
                per_mib: 1048576 / logical,
                parts: Vec::new(),
                generation: String::new(),
            }
        } else {
            if !signatures
                .lines()
                .all(|l| matches!(l.trim(), "gpt" | "PMBR"))
            {
                return Err(invalid());
            }
            read("sfdisk", &["--verify"], disk)?;
            Self::parse(disk, &read("sfdisk", &["--dump"], disk)?)?
        };
        table.generation = fs::read_to_string(sys.join("diskseq"))?;
        if table.per_mib != 1048576 / logical || table.end > sectors / (logical / 512) {
            return Err(invalid());
        }
        let mut count = 0;
        for entry in fs::read_dir(&sys)? {
            let path = entry?.path();
            if !path.join("partition").exists() {
                continue;
            }
            count += 1;
            let n = number(&fs::read_to_string(path.join("partition"))?)?;
            let p = table
                .parts
                .iter_mut()
                .find(|p| u64::from(p.number) == n)
                .ok_or_else(invalid)?;
            let dev = partition_path(disk, p.number);
            if path.file_name() != dev.file_name()
                || fs::read_dir(path.join("holders"))?.next().is_some()
                || number(&fs::read_to_string(path.join("start"))?)? != p.start * (logical / 512)
                || number(&fs::read_to_string(path.join("size"))?)? != p.size * (logical / 512)
            {
                return Err(invalid());
            }
            let signatures = read(
                "wipefs",
                &["--no-act", "--noheadings", "--output", "TYPE"],
                &dev,
            )?;
            let mut kinds: Vec<_> = signatures.split_whitespace().collect();
            kinds.sort_unstable();
            kinds.dedup();
            p.fs = kinds.join("+");
        }
        if count != table.parts.len() || fs::read_dir(sys.join("holders"))?.next().is_some() {
            return Err(invalid());
        }
        Ok(table)
    }

    pub fn free(&self) -> Vec<(u64, u64)> {
        let mut cursor = self.first;
        let mut gaps = vec![];
        for (start, end) in self
            .parts
            .iter()
            .map(|p| (p.start, p.start + p.size))
            .chain([(self.end, self.end)])
        {
            let aligned = cursor.div_ceil(self.per_mib) * self.per_mib;
            let mib = start.saturating_sub(aligned) / self.per_mib;
            if mib > 0 {
                gaps.push((aligned, mib))
            }
            cursor = end;
        }
        gaps
    }

    pub fn path(&self, n: u32) -> PathBuf {
        partition_path(&self.disk, n)
    }

    pub fn capacity(&self, target: Target, esp: Option<u32>, dual: bool) -> Option<u64> {
        if let Some(n) = esp {
            self.parts.iter().find(|p| p.number == n && p.esp())?;
        } else if dual || self.parts.iter().any(|p| p.kind == EFI) {
            return None;
        }
        let size = match target {
            Target::Existing(n) if !dual && esp.is_some() => {
                self.parts.iter().find(|p| p.number == n && p.linux())?.size / self.per_mib
            }
            Target::Free(at) if self.parts.len() + 1 + usize::from(esp.is_none()) <= 128 => {
                let (_, mib) = self.free().into_iter().find(|(s, _)| *s == at)?;
                if esp.is_some() {
                    mib
                } else {
                    mib.checked_sub(ESP_MIB)?
                }
            }
            _ => return None,
        };
        (size >= MIN_MIB).then_some(size)
    }
}

impl Selection {
    pub fn validate(&self) -> Result<()> {
        let max = self
            .table
            .capacity(self.target, self.esp, self.dual)
            .ok_or_else(invalid)?;
        if self.mib < MIN_MIB
            || self.mib > max
            || (matches!(self.target, Target::Existing(_)) && self.mib != max)
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn script(&self) -> Result<String> {
        self.validate()?;
        let Target::Free(mut at) = self.target else {
            return Ok(String::new());
        };
        let mut script = String::new();
        if self.table.id.is_empty() {
            script.push_str("label: gpt\n")
        }
        if self.esp.is_none() {
            let size = ESP_MIB * self.table.per_mib;
            script.push_str(&format!(
                "start={at}, size={size}, type={EFI}, name=\"FERNESP\"\n"
            ));
            at += size;
        }
        let size = self.mib * self.table.per_mib;
        script.push_str(&format!(
            "start={at}, size={size}, type={LINUX}, name=\"FERNROOT\"\n"
        ));
        Ok(script)
    }

    pub fn empty_disk(&self) -> bool {
        self.table.id.is_empty()
    }

    pub fn check_result(&self, after: &Table) -> Result<(u32, u32)> {
        self.validate()?;
        let old = &self.table;
        if after.disk != old.disk
            || after.generation != old.generation
            || after.per_mib != old.per_mib
            || (!self.empty_disk() && after.id != old.id)
            || !old.parts.iter().all(|p| after.parts.contains(p))
        {
            return Err(invalid());
        }
        let Target::Free(at) = self.target else {
            if let (Target::Existing(n), Some(e)) = (self.target, self.esp) {
                if old == after {
                    return Ok((e, n));
                }
            }
            return Err(invalid());
        };
        let new: Vec<_> = after
            .parts
            .iter()
            .filter(|p| !old.parts.contains(p))
            .collect();
        if new.len() != 1 + usize::from(self.esp.is_none()) || new.iter().any(|p| !p.fs.is_empty())
        {
            return Err(invalid());
        }
        let (e, start) = if let Some(e) = self.esp {
            (e, at)
        } else {
            if new[0].kind != EFI || new[0].start != at || new[0].size != ESP_MIB * old.per_mib {
                return Err(invalid());
            }
            (new[0].number, at + new[0].size)
        };
        let root = new.last().ok_or_else(invalid)?;
        if root.kind != LINUX || root.start != start || root.size != self.mib * old.per_mib {
            return Err(invalid());
        }
        Ok((e, root.number))
    }
}

#[derive(Clone, Debug)]
pub enum Mode {
    Erase,
    Keep(Selection),
}

#[cfg(test)]
mod tests {
    use super::*;
    fn table(sector: u64) -> Table {
        let per = 1048576 / sector;
        let s=format!("label: gpt\nlabel-id: 0123\ndevice: /dev/nvme0n1\nunit: sectors\nfirst-lba: {per}\nlast-lba: {}\nsector-size: {sector}\n\n/dev/nvme0n1p4 : start={per},size={},type={EFI},uuid=a\n/dev/nvme0n1p9 : start={}, size={}, type={LINUX}, uuid=b, name=\"a, start=0\"\n",per*22600-1,per*511,per*512,per*10000);
        let mut t = Table::parse(Path::new("/dev/nvme0n1"), &s).unwrap();
        t.parts[0].fs = "vfat".into();
        t.parts[1].fs = "ext4".into();
        t
    }
    fn dual(sector: u64) -> Selection {
        let table = table(sector);
        let at = table.free()[0].0;
        Selection {
            table,
            esp: Some(4),
            dual: true,
            target: Target::Free(at),
            mib: 9000,
        }
    }
    #[test]
    fn free_is_aligned_on_512_and_4k() {
        for sector in [512, 4096] {
            let s = dual(sector);
            let per = 1048576 / sector;
            assert_eq!(s.table.free(), [(10512 * per, 12088)]);
            assert_eq!(
                s.script().unwrap(),
                format!(
                    "start={}, size={}, type={LINUX}, name=\"FERNROOT\"\n",
                    10512 * per,
                    9000 * per
                )
            );
        }
    }
    #[test]
    fn rejects_dual_over_existing_or_outside_gap() {
        let mut s = dual(512);
        s.target = Target::Existing(9);
        s.mib = 10000;
        assert!(s.script().is_err());
        s.target = Target::Free(2048);
        assert!(s.script().is_err());
        s.target = Target::Free(s.table.free()[0].0);
        for n in [0, 8191, 12089, u64::MAX] {
            s.mib = n;
            assert!(s.script().is_err());
        }
        s.mib = 9000;
        s.esp = None;
        assert!(s.script().is_err());
    }
    #[test]
    fn manual_reuses_only_selected_linux_partition() {
        let mut s = dual(512);
        s.dual = false;
        s.target = Target::Existing(9);
        s.mib = 10000;
        assert_eq!(s.script().unwrap(), "");
        assert_eq!(s.check_result(&s.table).unwrap(), (4, 9));
        for fs in [
            "ntfs",
            "vfat",
            "crypto_LUKS",
            "LVM2_member",
            "linux_raid_member",
        ] {
            s.table.parts[1].fs = fs.into();
            assert!(s.script().is_err());
        }
        s.target = Target::Existing(4);
        assert!(s.script().is_err());
    }
    #[test]
    fn reject_changed_table_or_old_signature_before_mkfs() {
        let s = dual(512);
        let mut t = s.table.clone();
        t.parts.push(Part {
            number: 1,
            start: t.free()[0].0,
            size: 9000 * t.per_mib,
            kind: LINUX.into(),
            uuid: "new".into(),
            fs: String::new(),
        });
        assert_eq!(s.check_result(&t).unwrap(), (4, 1));
        t.parts[2].fs = "ntfs".into();
        assert!(s.check_result(&t).is_err());
        t.parts[2].fs.clear();
        t.parts[1].start += 1;
        assert!(s.check_result(&t).is_err());
        t.parts[1].start -= 1;
        t.generation = "other".into();
        assert!(s.check_result(&t).is_err());
    }
    #[test]
    fn manual_blank_reserves_esp_and_keeps_remainder() {
        let mut s = dual(4096);
        s.table.parts.clear();
        s.table.id.clear();
        s.esp = None;
        s.dual = false;
        s.target = Target::Free(256);
        assert_eq!(s.table.capacity(s.target, None, false), Some(22087));
        assert!(s
            .script()
            .unwrap()
            .starts_with("label: gpt\nstart=256, size=131072,"));
        assert!(s.script().unwrap().contains("start=131328, size=2304000,"));
    }
    #[test]
    fn reject_malformed_dump() {
        for s in ["", "label: dos","label: gpt\nsector-size: 0","label: gpt\nunit: sectors\nsector-size: 4096\nlabel-id: x\ndevice: /dev/vda\nfirst-lba: 34\nlast-lba: 9999\n/dev/vda1 : start=55, size=9999, type=1, uuid=1"]{
            assert!(Table::parse(Path::new("/dev/vda"),s).is_err());
        }
    }
}
