//! 阅读与库存共用的轻量索引。只缓存页表，不在缓存中持有文件句柄或图片数据。
use crate::{extensions::PathIsImg, pdf_reader};
use eyre::{ensure, Result};
use indexmap::IndexMap;
use parking_lot::Mutex;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::SystemTime,
};

const BUDGET: usize = 16 * 1024 * 1024;
const LIMIT: usize = 2048;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Stamp {
    modified: SystemTime,
    size: u64,
}
impl Stamp {
    fn read(path: &Path) -> io::Result<Self> {
        let meta = path.metadata()?;
        Ok(Self {
            modified: meta.modified()?,
            size: meta.len(),
        })
    }
}

#[derive(Clone)]
enum Parsed {
    Pdf(Arc<[pdf_reader::Chapter]>),
    Cbz(Arc<CbzIndex>),
}

struct Entry {
    stamp: Stamp,
    cost: usize,
    index: Parsed,
}

#[derive(Default)]
struct IndexCache {
    entries: IndexMap<PathBuf, Entry>,
    cost: usize,
}

static CACHE: LazyLock<Mutex<IndexCache>> = LazyLock::new(Default::default);

pub(super) fn clear() {
    *CACHE.lock() = IndexCache::default();
}

fn cached(path: &Path, parse: impl FnOnce() -> Result<(Parsed, usize)>) -> Result<Parsed> {
    let stamp = Stamp::read(path)?;
    {
        let mut cache = CACHE.lock();
        if let Some((key, entry)) = cache.entries.shift_remove_entry(path) {
            if entry.stamp == stamp {
                let index = entry.index.clone();
                cache.entries.insert(key, entry);
                return Ok(index);
            }
            cache.cost -= entry.cost;
        }
    }
    // 大文件索引期间不阻塞其它漫画读取。正在被重新导出的文件不能污染缓存。
    let (index, cost) = parse()?;
    ensure!(Stamp::read(path)? == stamp, "文件已变更，请刷新后重试");
    if cost <= BUDGET {
        let mut cache = CACHE.lock();
        if let Some(old) = cache.entries.shift_remove(path) {
            cache.cost -= old.cost;
        }
        cache.entries.insert(
            path.to_owned(),
            Entry {
                stamp,
                cost,
                index: index.clone(),
            },
        );
        cache.cost += cost;
        while cache.cost > BUDGET || cache.entries.len() > LIMIT {
            if let Some((_, entry)) = cache.entries.shift_remove_index(0) {
                cache.cost -= entry.cost;
            }
        }
    }
    Ok(index)
}

pub(super) fn pdf(path: &Path) -> Result<Arc<[pdf_reader::Chapter]>> {
    match cached(path, || {
        let chapters = pdf_reader::open(path)?;
        let cost = chapters
            .iter()
            .map(|ch| 128 + ch.title.len() + 64 * ch.len())
            .sum();
        Ok((Parsed::Pdf(chapters.into()), cost))
    })? {
        Parsed::Pdf(items) => Ok(items),
        _ => Err(eyre::eyre!("PDF 文件类型错误")),
    }
}

// ZipArchive 克隆会共享中央目录。每个副本按需独立打开文件，避免并发 seek 串页、
// Windows 文件锁阻止覆盖及大书库耗尽 Android 文件句柄。
#[derive(Debug)]
struct ArchiveFile {
    path: Arc<PathBuf>,
    file: Option<File>,
}
impl Clone for ArchiveFile {
    fn clone(&self) -> Self {
        Self {
            path: Arc::clone(&self.path),
            file: None,
        }
    }
}
impl ArchiveFile {
    fn get(&mut self) -> io::Result<&mut File> {
        if self.file.is_none() {
            self.file = Some(File::open(self.path.as_ref())?);
        }
        Ok(self.file.as_mut().unwrap())
    }
}
impl Read for ArchiveFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.get()?.read(buf)
    }
}
impl Seek for ArchiveFile {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.get()?.seek(pos)
    }
}

#[derive(Debug)]
pub(super) struct CbzIndex {
    pub(super) pages: Arc<[String]>,
    archive: zip::ZipArchive<ArchiveFile>,
}

impl CbzIndex {
    pub(super) fn read(&self, name: &str) -> Result<Vec<u8>> {
        use super::MAX_CBZ_PAGE_BYTES;
        let mut archive = self.archive.clone();
        let entry = archive.by_name(name)?;
        let size = entry.size();
        ensure!(
            (1..=MAX_CBZ_PAGE_BYTES).contains(&size),
            "cbz 图片尺寸异常：{size}"
        );
        let mut buffer = Vec::with_capacity(size as usize);
        entry
            .take(MAX_CBZ_PAGE_BYTES + 1)
            .read_to_end(&mut buffer)?;
        ensure!(buffer.len() as u64 == size, "cbz 图片长度不符");
        Ok(buffer)
    }
}

pub(super) fn cbz(path: &Path) -> Result<Arc<CbzIndex>> {
    match cached(path, || {
        let archive = zip::ZipArchive::new(ArchiveFile {
            path: Arc::new(path.to_owned()),
            file: None,
        })?;
        let mut pages: Vec<_> = archive
            .file_names()
            .filter(|name| Path::new(name).is_img())
            .map(str::to_owned)
            .collect();
        pages.sort_by(|a, b| super::natural_cmp(a, b));
        let cost = archive.len() * 512 + archive.file_names().map(|n| n.len() * 2).sum::<usize>();
        Ok((
            Parsed::Cbz(Arc::new(CbzIndex {
                pages: pages.into(),
                archive: archive.clone(),
            })),
            cost,
        ))
    })? {
        Parsed::Cbz(index) => Ok(index),
        _ => Err(eyre::eyre!("CBZ 文件类型错误")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn cbz_replaces_cached_index_when_file_changes() -> Result<()> {
        let dir = crate::export::PdfScratch::new(&std::env::temp_dir())?;
        let path = dir.path().join("sample.cbz");
        let write = |titles: &[&str]| -> Result<()> {
            let mut pack = zip::ZipWriter::new(File::create(&path)?);
            for name in titles {
                pack.start_file(*name, zip::write::SimpleFileOptions::default())?;
                pack.write_all(name.as_bytes())?;
            }
            pack.finish()?;
            Ok(())
        };
        write(&["10.jpg", "2.jpg"])?;
        let first = cbz(&path)?;
        assert_eq!(first.pages[0], "2.jpg");
        assert!(Arc::ptr_eq(&first, &cbz(&path)?));
        write(&["1.jpg"])?;
        let second = cbz(&path)?;
        assert_eq!(second.pages.len(), 1);
        assert_eq!(second.read("1.jpg")?, b"1.jpg");
        std::fs::remove_file(&path)?;
        assert!(cbz(&path).is_err());
        Ok(())
    }
}
