//! 页流直接写入目标文件同目录的临时文件，仅在内存保留交叉引用表和章节目录。
use eyre::{ensure, Result};
use std::{
    fs::File,
    io::{BufWriter, Seek, Write},
    path::{Path, PathBuf},
};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) struct PdfWriter {
    out: BufWriter<File>,
    temp: Temp,
    target: PathBuf,
    offsets: Vec<u64>,
    pages: Vec<usize>,
    chapters: Vec<(usize, String)>,
    pending: Option<i64>,
}

impl PdfWriter {
    pub fn new(target: &Path) -> Result<Self> {
        let path = target.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let mut out = BufWriter::new(File::create_new(&path)?);
        let temp = Temp(path);
        out.write_all(b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n")?;
        Ok(Self {
            out,
            temp,
            target: target.into(),
            offsets: vec![0; 3],
            pages: vec![],
            chapters: vec![],
            pending: None,
        })
    }

    fn begin(&mut self, id: usize) -> Result<()> {
        let offset = self.out.stream_position()?;
        ensure!(
            offset < 10_000_000_000,
            "PDF 超过交叉引用表上限，请分章导出"
        );
        if id == self.offsets.len() {
            self.offsets.push(offset)
        } else {
            self.offsets[id] = offset
        }
        writeln!(self.out, "{id} 0 obj")?;
        Ok(())
    }

    pub fn chapter(&mut self, id: i64, title: &str) -> Result<()> {
        ensure!(self.pending.is_none(), "章节没有图片");
        self.pending = Some(id);
        self.chapters.push((self.pages.len(), title.into()));
        Ok(())
    }

    pub fn page(&mut self, mut bytes: Vec<u8>) -> Result<()> {
        ensure!(self.pages.len() < 50_000, "页数超限，请分章导出");
        if !matches!(
            image::guess_format(&bytes)?,
            image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP
        ) {
            let rgb = image::load_from_memory(&bytes)?.into_rgb8();
            bytes.clear();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90)
                .encode_image(&rgb)?;
        }
        let stream = lopdf::xobject::image_from(bytes)?;
        let d = &stream.dict;
        let w = d.get(b"Width")?.as_i64()?;
        let h = d.get(b"Height")?.as_i64()?;
        ensure!(
            w * h <= 40_000_000
                && w <= 65535
                && h <= 65535
                && stream.content.len() <= 64 * 1024 * 1024,
            "图片超出本地阅读器限制"
        );
        let bits = d.get(b"BitsPerComponent")?.as_i64()?;
        let color = std::str::from_utf8(d.get(b"ColorSpace")?.as_name()?)?;
        let filter = match d.get(b"Filter") {
            Ok(v) => format!("/Filter/{}", std::str::from_utf8(v.as_name()?)?),
            Err(_) => String::new(),
        };
        let img = self.offsets.len();
        self.begin(img)?;
        writeln!(self.out,"<</Type/XObject/Subtype/Image/Width {w}/Height {h}/BitsPerComponent {bits}/ColorSpace/{color}{filter}/Length {}>>stream",stream.content.len())?;
        self.out.write_all(&stream.content)?;
        writeln!(self.out, "\nendstream\nendobj")?;
        let content = img + 1;
        self.begin(content)?;
        let draw = format!("q {w} 0 0 {h} 0 0 cm /X1 Do Q");
        writeln!(
            self.out,
            "<</Length {}>>stream\n{draw}\nendstream\nendobj",
            draw.len()
        )?;
        let page = img + 2;
        self.begin(page)?;
        let marker = self
            .pending
            .take()
            .map(|id| format!("/JMChapterID {id}"))
            .unwrap_or_default();
        writeln!(self.out,"<</Type/Page/Parent 2 0 R/MediaBox[0 0 {w} {h}]/Contents {content} 0 R/Resources<</XObject<</X1 {img} 0 R>>>>{marker}>>\nendobj")?;
        self.pages.push(page);
        Ok(())
    }

    fn outlines(&mut self) -> Result<String> {
        let count = self.chapters.len();
        if count == 0 {
            return Ok(String::new());
        }
        let root = self.offsets.len();
        self.begin(root)?;
        writeln!(
            self.out,
            "<</Type/Outlines/Count {count}/First {} 0 R/Last {} 0 R>>\nendobj",
            root + 1,
            root + count * 2 - 1
        )?;
        for i in 0..count {
            let item = root + i * 2 + 1;
            self.begin(item)?;
            write!(self.out, "<</Title<FEFF")?;
            for word in self.chapters[i].1.encode_utf16() {
                write!(self.out, "{word:04X}")?;
            }
            write!(self.out, ">/Parent {root} 0 R/A {} 0 R", item + 1)?;
            if i > 0 {
                write!(self.out, "/Prev {} 0 R", item - 2)?;
            }
            if i + 1 < count {
                write!(self.out, "/Next {} 0 R", item + 2)?;
            }
            writeln!(self.out, ">>\nendobj")?;
            self.begin(item + 1)?;
            writeln!(
                self.out,
                "<</S/GoTo/D[{} 0 R/Fit]>>\nendobj",
                self.pages[self.chapters[i].0]
            )?;
        }
        Ok(format!("/Outlines {root} 0 R"))
    }

    pub fn finish(mut self) -> Result<()> {
        ensure!(
            !self.pages.is_empty() && self.pending.is_none(),
            "章节没有图片"
        );
        let outline = self.outlines()?;
        self.begin(2)?;
        write!(self.out, "<</Type/Pages/Count {}/Kids[", self.pages.len())?;
        for page in self.pages {
            write!(self.out, "{page} 0 R ")?;
        }
        writeln!(self.out, "]>>\nendobj")?;
        self.offsets[1] = self.out.stream_position()?;
        writeln!(
            self.out,
            "1 0 obj\n<</Type/Catalog/Pages 2 0 R{outline}>>\nendobj"
        )?;
        let start = self.out.stream_position()?;
        ensure!(start < 10_000_000_000, "PDF 文件过大，请分章导出");
        let n = self.offsets.len();
        writeln!(self.out, "xref\n0 {n}\n0000000000 65535 f ")?;
        for offset in self.offsets.iter().skip(1) {
            writeln!(self.out, "{offset:010} 00000 n ")?;
        }
        write!(
            self.out,
            "trailer\n<</Size {n}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF"
        )?;
        self.out.flush()?;
        self.out.get_ref().sync_all()?;
        drop(self.out);
        super::publish_export(&self.temp.0, &self.target)
    }
}
