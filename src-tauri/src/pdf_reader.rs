//! 禁漫书架导出的单图页面。只读 lopdf 写出的独立对象头，按 Length 跳过流。
//! 不使用 Document::load，避免为整本漫画分配图片缓冲。
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
};

use bytes::Bytes;
use eyre::{ensure, eyre, OptionExt, Result};
use lopdf::{xref::XrefEntry, Dictionary, Document, Object, ObjectId, Reader};

const MAX_HEADER: u64 = 1024 * 1024;
const MAX_PAGES: usize = 50_000;
const MAX_STREAM: u64 = 64 * 1024 * 1024;
const MAX_OUTPUT: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Chapter {
    pub id: Option<i64>,
    pub title: String,
    path: Arc<PathBuf>,
    pages: Arc<[Image]>,
}

#[derive(Debug)]
struct Image {
    offset: u64,
    length: u64,
    width: u32,
    height: u32,
    format: Format,
}

#[derive(Debug)]
enum Format {
    Jpeg,
    Pixels {
        compressed: bool,
        gray: bool,
        deep: bool,
    },
}

fn integer(dict: &Dictionary, key: &[u8]) -> Result<u64> {
    Ok(dict.get(key)?.as_i64()?.try_into()?)
}

impl Image {
    fn new(dict: &Dictionary, offset: u64, length: u64) -> Result<Self> {
        let width = integer(dict, b"Width")?;
        let height = integer(dict, b"Height")?;
        ensure!(
            (1..=65535).contains(&width)
                && (1..=65535).contains(&height)
                && width * height <= 40_000_000
                && (1..=MAX_STREAM).contains(&length),
            "PDF 图片尺寸超限"
        );
        let format = match dict.get(b"Filter").ok().map(Object::as_name).transpose()? {
            Some(b"DCTDecode") => Format::Jpeg,
            filter @ (None | Some(b"FlateDecode")) => {
                ensure!(!dict.has(b"DecodeParms"), "不支持的像素预测编码");
                let color = dict.get(b"ColorSpace")?.as_name()?;
                let bits = integer(dict, b"BitsPerComponent")?;
                ensure!(
                    matches!(color, b"DeviceGray" | b"DeviceRGB") && matches!(bits, 8 | 16),
                    "不支持的颜色空间"
                );
                Format::Pixels {
                    compressed: filter.is_some(),
                    gray: color == b"DeviceGray",
                    deep: bits == 16,
                }
            }
            _ => return Err(eyre!("不支持的图片压缩格式")),
        };
        Ok(Self {
            width: width as u32,
            height: height as u32,
            offset,
            length,
            format,
        })
    }
}

impl Chapter {
    pub fn ratios(&self) -> Vec<f32> {
        self.pages
            .iter()
            .map(|page| page.height as f32 / page.width as f32)
            .collect()
    }

    pub fn len(&self) -> usize {
        self.pages.len()
    }

    pub fn read(&self, index: usize) -> Result<(Bytes, &'static str)> {
        let image = self.pages.get(index).ok_or_eyre("PDF 页码越界")?;
        let mut file = File::open(self.path.as_ref())?;
        file.seek(SeekFrom::Start(image.offset))?;
        let stream = file.take(image.length);
        match image.format {
            Format::Jpeg => {
                ensure!(image.length <= MAX_OUTPUT as u64, "PDF JPEG 过大");
                let mut data = vec![0; image.length as usize];
                let mut input = stream;
                input.read_exact(&mut data)?;
                ensure!(data.starts_with(&[0xff, 0xd8]), "PDF JPEG 已损坏");
                Ok((data.into(), "image/jpeg"))
            }
            Format::Pixels {
                compressed,
                gray,
                deep,
            } => {
                let input: Box<dyn Read> = if compressed {
                    Box::new(flate2::read::ZlibDecoder::new(stream))
                } else {
                    Box::new(stream)
                };
                // 大图按行转成 PNG，限制输出，避免同时持有压缩流和整幅解码位图。
                let mut output = LimitedBuffer(Vec::new());
                let mut encoder = png::Encoder::new(&mut output, image.width, image.height);
                encoder.set_color(if gray {
                    png::ColorType::Grayscale
                } else {
                    png::ColorType::Rgb
                });
                encoder.set_depth(if deep {
                    png::BitDepth::Sixteen
                } else {
                    png::BitDepth::Eight
                });
                encoder.set_compression(png::Compression::Fast);
                let mut writer = encoder.write_header()?;
                {
                    let mut sink = writer.stream_writer()?;
                    let expected = u64::from(image.width)
                        * u64::from(image.height)
                        * if gray { 1 } else { 3 }
                        * if deep { 2 } else { 1 };
                    let size = io::copy(&mut input.take(expected + 1), &mut sink)?;
                    ensure!(size == expected, "PDF 像素长度不符");
                    sink.finish()?;
                }
                writer.finish()?;
                Ok((output.0.into(), "image/png"))
            }
        }
    }
}

struct LimitedBuffer(Vec<u8>);
impl io::Write for LimitedBuffer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.0.len() + buf.len() > MAX_OUTPUT {
            return Err(io::Error::other("PDF 单页编码超过上限"));
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Index {
    images: HashMap<ObjectId, Image>,
    pages: HashMap<ObjectId, (ObjectId, Option<i64>)>,
    order: Vec<ObjectId>,
    bookmarks: HashMap<ObjectId, String>,
    destinations: HashMap<ObjectId, ObjectId>,
}

impl Index {
    fn record(&mut self, id: ObjectId, dict: &Dictionary, offset: u64, len: u64) -> Result<()> {
        match dict.get(b"Type").and_then(Object::as_name).ok() {
            Some(b"XObject") => {
                ensure!(dict.get(b"Subtype")?.as_name()? == b"Image", "不是单图 PDF");
                self.images.insert(id, Image::new(dict, offset, len)?);
            }
            Some(b"Pages") => {
                let kids = dict.get(b"Kids")?.as_array()?;
                ensure!(
                    self.order.is_empty() && kids.len() <= MAX_PAGES,
                    "不支持的 PDF 页树"
                );
                for kid in kids {
                    self.order.push(kid.as_reference()?);
                }
            }
            Some(b"Page") => {
                let objects = dict
                    .get(b"Resources")?
                    .as_dict()?
                    .get(b"XObject")?
                    .as_dict()?;
                ensure!(objects.len() == 1, "仅支持单图页面");
                let image = objects
                    .iter()
                    .next()
                    .ok_or_eyre("PDF 页面缺少图片")?
                    .1
                    .as_reference()?;
                let chapter = dict
                    .get(b"JMChapterID")
                    .and_then(Object::as_i64)
                    .ok()
                    .filter(|id| *id > 0);
                self.pages.insert(id, (image, chapter));
            }
            _ if dict.has(b"Title") && dict.has(b"A") => {
                let title = lopdf::decode_text_string(dict.get(b"Title")?)?;
                self.bookmarks
                    .insert(dict.get(b"A")?.as_reference()?, title);
            }
            _ if dict.has(b"D") => {
                let dest = dict.get(b"D")?.as_array()?.first().ok_or_eyre("空书签")?;
                self.destinations.insert(id, dest.as_reference()?);
            }
            _ => {}
        }
        Ok(())
    }

    fn chapters(mut self, path: &Path) -> Result<Vec<Chapter>> {
        ensure!(
            !self.order.is_empty() && self.pages.len() == self.order.len(),
            "PDF 页数不符"
        );
        let mut titles = HashMap::new();
        for (action, title) in self.bookmarks {
            if let Some(page) = self.destinations.get(&action) {
                titles.insert(*page, title);
            }
        }
        let mut groups: Vec<(String, Option<i64>, Vec<Image>)> = Vec::new();
        for page in self.order {
            let (image, id) = self.pages.remove(&page).ok_or_eyre("PDF 页面丢失")?;
            let title = titles.remove(&page);
            if groups.is_empty() || title.is_some() || id.is_some() {
                let name = title.unwrap_or_else(|| {
                    path.file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                });
                groups.push((name, id, Vec::new()));
            }
            groups
                .last_mut()
                .ok_or_eyre("缺少章节")?
                .2
                .push(self.images.remove(&image).ok_or_eyre("PDF 图片丢失")?);
        }
        let path = Arc::new(path.to_owned());
        Ok(groups
            .into_iter()
            .map(|(title, id, pages)| Chapter {
                title,
                id,
                path: path.clone(),
                pages: pages.into(),
            })
            .collect())
    }
}

fn line(input: &mut BufReader<File>, buffer: &mut Vec<u8>) -> Result<()> {
    let remaining = MAX_HEADER.saturating_sub(buffer.len() as u64);
    ensure!(
        input.take(remaining).read_until(b'\n', buffer)? > 0 && buffer.ends_with(b"\n"),
        "PDF 对象头截断或超限"
    );
    Ok(())
}

// 只向 lopdf 单对象解析器提供字典，图片流从不进入解析器。
pub fn open(path: &Path) -> Result<Vec<Chapter>> {
    let mut input = BufReader::with_capacity(4096, File::open(path)?);
    let size = input.get_ref().metadata()?.len();
    let mut data = Vec::new();
    line(&mut input, &mut data)?;
    ensure!(data.starts_with(b"%PDF-"), "无效 PDF 文件头");
    let mut index = Index::default();
    let mut budget = 48 * 1024 * 1024usize;
    for _ in 0..(MAX_PAGES * 6) {
        data.clear();
        line(&mut input, &mut data)?;
        if data.starts_with(b"%") || data == b"\n" {
            continue;
        }
        if data == b"xref\n" || data == b"startxref\n" {
            break;
        }
        let mut words = std::str::from_utf8(&data)?.split_whitespace();
        let id: u32 = words.next().ok_or_eyre("无效对象")?.parse()?;
        ensure!(
            words.next() == Some("0") && words.next() == Some("obj"),
            "不支持的 PDF 对象"
        );
        line(&mut input, &mut data)?;
        let stream = data.ends_with(b">>stream\n");
        if stream {
            data.truncate(data.len() - 7);
            data.extend_from_slice(b"\nendobj\n");
        } else {
            while !data.ends_with(b"\nendobj\n") {
                line(&mut input, &mut data)?;
            }
        }
        budget = budget.checked_sub(data.len()).ok_or_eyre("PDF 索引过大")?;
        ensure!(
            data.iter().filter(|&&c| c == b'<' || c == b'[').count() < 128,
            "PDF 对象过于复杂"
        );
        let mut doc = Document::new();
        doc.reference_table.insert(
            id,
            XrefEntry::Normal {
                offset: 0,
                generation: 0,
            },
        );
        let reader = Reader {
            buffer: &data,
            document: doc,
        };
        let object = reader.get_object((id, 0), &mut HashSet::new())?;
        let dict = object.as_dict()?;
        let len = if stream { integer(dict, b"Length")? } else { 0 };
        let offset = input.stream_position()?;
        index.record((id, 0), dict, offset, len)?;
        if stream {
            ensure!(len <= size.saturating_sub(offset), "PDF 数据截断");
            input.seek_relative(len.try_into()?)?;
            data.clear();
            for _ in 0..3 {
                line(&mut input, &mut data)?;
            }
            ensure!(
                matches!(
                    data.as_slice(),
                    b"\nendstream\nendobj\n" | b"\nendstream \nendobj\n"
                ),
                "PDF 流长度不符"
            );
        }
    }
    let mut tail = [0; 5];
    input.seek(SeekFrom::End(-5))?;
    input.read_exact(&mut tail)?;
    ensure!(&tail == b"%%EOF", "PDF 未写完");
    index.chapters(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 大文件路径只验证跨流定位与最后一页，避免日常单测生成大文件。
    #[test]
    #[ignore = "large file I/O test"]
    fn sparse_gigabyte_page_offsets() -> Result<()> {
        use std::io::Write;
        let tmp = crate::export::PdfScratch::new(&std::env::temp_dir())?;
        let path = tmp.path().join("large.pdf");
        let mut file = File::create(&path)?;
        writeln!(file, "%PDF-1.5")?;
        let count = 1025;
        let mut kids = String::new();
        for index in 0..count {
            let img = index * 2 + 1;
            let page = img + 1;
            writeln!(file,"{img} 0 obj\n<</Type/XObject/Subtype/Image/Width 1/Height 1/Filter/DCTDecode/Length 1048576>>stream")?;
            file.write_all(&[255, 216])?;
            file.seek(SeekFrom::Current(1048570))?;
            file.write_all(&(index as u32).to_be_bytes())?;
            writeln!(file,"\nendstream \nendobj\n{page} 0 obj\n<</Type/Page/Resources<</XObject<</X1 {img} 0 R>>>>>>\nendobj")?;
            kids.push_str(&format!("{page} 0 R "));
        }
        write!(
            file,
            "3000 0 obj\n<</Type/Pages/Kids[{kids}]>>\nendobj\nxref\n%%EOF"
        )?;
        drop(file);
        let chapters = open(&path)?;
        assert_eq!(chapters[0].len(), count);
        for i in [count - 1, 0, count / 2] {
            let bytes = chapters[0].read(i)?.0;
            assert_eq!(&bytes[bytes.len() - 4..], &(i as u32).to_be_bytes());
        }
        Ok(())
    }

    // 用本机现有导出文件做只读验证，不将用户文件写入仓库。
    #[test]
    #[ignore = "set JM_TEST_PDF to a local shelf export"]
    fn check_existing_export() -> Result<()> {
        let path = PathBuf::from(std::env::var_os("JM_TEST_PDF").ok_or_eyre("缺少测试路径")?);
        let chapters = open(&path)?;
        let mut count = 0;
        for ch in &chapters {
            for n in 0..ch.len() {
                let (bytes, _) = ch.read(n)?;
                image::load_from_memory(&bytes)?;
                count += 1;
            }
        }
        println!("decoded {} pages, {} sections", count, chapters.len());
        let parent = path.parent().and_then(Path::parent).unwrap();
        let metadata = parent.join("元数据.json");
        if metadata.is_file() {
            let book = crate::types::Comic::from_metadata(&metadata)?;
            let state = crate::reader::ReaderState::default();
            let session = crate::reader::open_reader_mixed(&state, &book, None, Some(parent))?;
            assert_eq!(
                session
                    .chapters
                    .iter()
                    .filter(|ch| ch.pdf && !ch.online)
                    .map(|ch| ch.page_count)
                    .sum::<usize>(),
                count
            );
            println!(
                "mixed reader local PDF chapters: {}, remote: {}",
                session.chapters.iter().filter(|c| c.pdf).count(),
                session.chapters.iter().filter(|c| c.online).count()
            );
        }
        Ok(())
    }
}
