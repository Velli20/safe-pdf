use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use clap::Parser;
use pdf_cmap::cmap::{parser::CMapParser, token::CMapToken};

#[derive(Parser)]
#[command(name = "generate-cmaps")]
#[command(about = "Generate the predefined CMap table from Adobe CMap resources")]
struct Cli {
    /// Directory containing an Adobe cmap-resources checkout
    #[arg(long)]
    source_dir: PathBuf,

    /// Output table file
    #[arg(long, default_value = "crates/pdf-cmap/data/predefined-cmaps.bin")]
    output: PathBuf,
}

#[derive(Debug)]
struct ParsedCMap {
    name: String,
    use_cmap: Option<String>,
    writing_mode: u8,
    code_space_ranges: Vec<ParsedCodeSpaceRange>,
    mappings: BTreeMap<u32, u16>,
}

#[derive(Debug, Clone, Copy)]
struct ParsedCodeSpaceRange {
    start: u32,
    end: u32,
    len: u8,
}

#[derive(Debug, Clone, Copy)]
struct ParsedCidRange {
    start: u32,
    end: u32,
    cid_start: u16,
}

type ExplicitCidChars = Vec<(u32, u16)>;

fn main() -> Result<()> {
    let cli = Cli::parse();

    generate_cmaps(&cli.source_dir, &cli.output)
}

/// Generate the binary predefined CMap table read by `pdf_cmap::predefined`.
fn generate_cmaps(source_dir: &Path, output: &Path) -> Result<()> {
    let root = project_root()?;
    let source_dir = absolutize_from_root(&root, source_dir);
    let output = absolutize_from_root(&root, output);

    let mut files = Vec::new();
    collect_files(&source_dir, &mut files)?;

    let mut cmaps = Vec::new();
    for file in files {
        let data = fs::read(&file)
            .with_context(|| format!("Failed to read CMap source {}", file.display()))?;
        if !data
            .windows("/CMapName".len())
            .any(|window| window == b"/CMapName")
        {
            continue;
        }
        let cmap = parse_cmap_source(&data)
            .with_context(|| format!("Failed to parse CMap source {}", file.display()))?;
        if !cmap.name.is_empty() {
            cmaps.push(cmap);
        }
    }

    cmaps.sort_by(|left, right| left.name.cmp(&right.name));
    cmaps.dedup_by(|left, right| left.name == right.name);

    let table = TableWriter::default().write_table(&cmaps)?;
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create output directory {}", parent.display()))?;
    }
    fs::write(&output, table)
        .with_context(|| format!("Failed to write generated CMaps to {}", output.display()))?;

    println!("Generated {} CMaps at {}", cmaps.len(), output.display());
    Ok(())
}

/// Returns the workspace root directory.
fn project_root() -> Result<PathBuf> {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").context("CARGO_MANIFEST_DIR not set")?;
    let root = Path::new(&manifest_dir)
        .parent()
        .and_then(Path::parent)
        .context("Failed to get workspace root directory")?
        .to_path_buf();

    Ok(root)
}

/// Resolve a command-line path relative to the workspace root when needed.
fn absolutize_from_root(root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

/// Recursively collect regular files under a source directory.
fn collect_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("Failed to read {}", dir.display()))? {
        let entry = entry.with_context(|| format!("Failed to read entry in {}", dir.display()))?;
        let path = entry.path();
        let metadata = entry
            .metadata()
            .with_context(|| format!("Failed to read metadata for {}", path.display()))?;
        if metadata.is_dir() {
            collect_files(&path, files)?;
        } else if metadata.is_file() {
            files.push(path);
        }
    }
    Ok(())
}

/// Parse one Adobe CMap resource script into the generator's intermediate model.
fn parse_cmap_source(data: &[u8]) -> Result<ParsedCMap> {
    let mut parser = CMapParser::from(data);
    let mut name = String::new();
    let mut use_cmap = None;
    let mut writing_mode = 0u8;
    let mut code_space_ranges = Vec::new();
    let mut mappings = BTreeMap::new();
    let mut last_name: Option<String> = None;

    while let Some(token) = parser.next_token_lenient()? {
        match token {
            CMapToken::Name(token_name) if token_name.as_slice() == b"CMapName" => {
                name = expect_name_string(&mut parser, "missing /CMapName value")?;
                last_name = None;
            }
            CMapToken::Name(token_name) if token_name.as_slice() == b"WMode" => {
                let mode = expect_integer(&mut parser, "missing /WMode value")?;
                writing_mode = if mode == 1 { 1 } else { 0 };
                last_name = None;
            }
            CMapToken::Name(token_name) => {
                last_name = Some(String::from_utf8(token_name)?);
            }
            CMapToken::UseCMap => {
                use_cmap = last_name.take();
            }
            CMapToken::BeginCodeSpaceRange => {
                parse_generator_codespace_ranges(&mut parser, &mut code_space_ranges)?;
                last_name = None;
            }
            CMapToken::BeginCidChar => {
                parse_generator_chars(&mut parser, &mut mappings, CMapToken::EndCidChar, true)?;
                last_name = None;
            }
            CMapToken::BeginBfChar => {
                parse_generator_chars(&mut parser, &mut mappings, CMapToken::EndBfChar, false)?;
                last_name = None;
            }
            CMapToken::BeginCidRange => {
                parse_generator_ranges(&mut parser, &mut mappings, CMapToken::EndCidRange, true)?;
                last_name = None;
            }
            CMapToken::BeginBfRange => {
                parse_generator_ranges(&mut parser, &mut mappings, CMapToken::EndBfRange, false)?;
                last_name = None;
            }
            _ => {
                last_name = None;
            }
        }
    }

    Ok(ParsedCMap {
        name,
        use_cmap,
        writing_mode,
        code_space_ranges,
        mappings,
    })
}

/// Parse a `begincodespacerange` block for generated predefined CMaps.
fn parse_generator_codespace_ranges(
    parser: &mut CMapParser<'_>,
    ranges: &mut Vec<ParsedCodeSpaceRange>,
) -> Result<()> {
    loop {
        match parser.next_token_lenient()? {
            Some(CMapToken::EndCodeSpaceRange) => return Ok(()),
            Some(CMapToken::HexString(start_bytes)) => {
                let end_bytes = expect_hex(parser, "missing codespace end")?;
                let len = u8::try_from(start_bytes.len())
                    .context("codespace byte length does not fit in u8")?;
                ranges.push(ParsedCodeSpaceRange {
                    start: bytes_to_u32(&start_bytes)?,
                    end: bytes_to_u32(&end_bytes)?,
                    len,
                });
            }
            Some(_) => bail!("invalid codespace range entry"),
            None => bail!("missing endcodespacerange"),
        }
    }
}

/// Parse a `begincidchar` or `beginbfchar` block for generated predefined CMaps.
fn parse_generator_chars(
    parser: &mut CMapParser<'_>,
    mappings: &mut BTreeMap<u32, u16>,
    end_token: CMapToken,
    integer_destination: bool,
) -> Result<()> {
    loop {
        match parser.next_token_lenient()? {
            Some(token) if token == end_token => return Ok(()),
            Some(CMapToken::HexString(code_bytes)) => {
                let code = bytes_to_u32(&code_bytes)?;
                let cid = if integer_destination {
                    expect_u16_integer(parser, "missing cidchar destination")?
                } else {
                    let cid_bytes = expect_hex(parser, "missing bfchar destination")?;
                    bytes_to_u16(&cid_bytes)?
                };
                mappings.insert(code, cid);
            }
            Some(_) => bail!("invalid char mapping entry"),
            None => bail!("missing char mapping end operator"),
        }
    }
}

/// Parse a `begincidrange` or `beginbfrange` block for generated predefined CMaps.
fn parse_generator_ranges(
    parser: &mut CMapParser<'_>,
    mappings: &mut BTreeMap<u32, u16>,
    end_token: CMapToken,
    integer_destination: bool,
) -> Result<()> {
    loop {
        match parser.next_token_lenient()? {
            Some(token) if token == end_token => return Ok(()),
            Some(CMapToken::HexString(start_bytes)) => {
                let end_bytes = expect_hex(parser, "missing range end")?;
                let start = bytes_to_u32(&start_bytes)?;
                let end = bytes_to_u32(&end_bytes)?;
                if integer_destination {
                    let cid = expect_u16_integer(parser, "missing cidrange destination")?;
                    insert_sequential_mapping(mappings, start, end, cid)?;
                } else {
                    parse_bfrange_destination(parser, mappings, start, end)?;
                }
            }
            Some(_) => bail!("invalid range mapping entry"),
            None => bail!("missing range mapping end operator"),
        }
    }
}

/// Parse the destination side of one `beginbfrange` entry.
fn parse_bfrange_destination(
    parser: &mut CMapParser<'_>,
    mappings: &mut BTreeMap<u32, u16>,
    start: u32,
    end: u32,
) -> Result<()> {
    match parser.next_token_lenient()? {
        Some(CMapToken::HexString(cid_bytes)) => {
            insert_sequential_mapping(mappings, start, end, bytes_to_u16(&cid_bytes)?)?;
        }
        Some(CMapToken::LeftSquareBracket) => {
            let mut code = start;
            loop {
                match parser.next_token_lenient()? {
                    Some(CMapToken::RightSquareBracket) => return Ok(()),
                    Some(CMapToken::HexString(cid_bytes)) => {
                        if code <= end {
                            mappings.insert(code, bytes_to_u16(&cid_bytes)?);
                            code = code.saturating_add(1);
                        }
                    }
                    Some(_) => bail!("invalid bfrange array destination"),
                    None => bail!("missing bfrange array terminator"),
                }
            }
        }
        Some(_) => bail!("invalid bfrange destination"),
        None => bail!("missing bfrange destination"),
    }
    Ok(())
}

/// Expand a sequential source-code to CID range into explicit mappings.
fn insert_sequential_mapping(
    mappings: &mut BTreeMap<u32, u16>,
    start: u32,
    end: u32,
    cid_start: u16,
) -> Result<()> {
    if start > end {
        bail!("range start is greater than end");
    }

    let mut code = start;
    loop {
        let offset = code
            .checked_sub(start)
            .context("range offset underflow while generating CMap")?;
        let offset = u16::try_from(offset).context("range offset does not fit in u16")?;
        let cid = cid_start
            .checked_add(offset)
            .context("CID range destination overflow")?;
        mappings.insert(code, cid);
        if code == end {
            break;
        }
        code = code
            .checked_add(1)
            .context("source code overflow while expanding CMap range")?;
    }
    Ok(())
}

/// Read the next token as a CMap name and convert it to UTF-8.
fn expect_name_string(parser: &mut CMapParser<'_>, message: &str) -> Result<String> {
    match parser.next_token_lenient()? {
        Some(CMapToken::Name(name)) => Ok(String::from_utf8(name)?),
        Some(_) | None => bail!("{message}"),
    }
}

/// Read the next token as a decoded PDF hex string.
fn expect_hex(parser: &mut CMapParser<'_>, message: &str) -> Result<Vec<u8>> {
    match parser.next_token_lenient()? {
        Some(CMapToken::HexString(bytes)) => Ok(bytes),
        Some(_) | None => bail!("{message}"),
    }
}

/// Read the next token as an integer.
fn expect_integer(parser: &mut CMapParser<'_>, message: &str) -> Result<i64> {
    match parser.next_token_lenient()? {
        Some(CMapToken::Integer(value)) => Ok(value),
        Some(_) | None => bail!("{message}"),
    }
}

/// Read the next token as an integer that fits in a CID-sized `u16`.
fn expect_u16_integer(parser: &mut CMapParser<'_>, message: &str) -> Result<u16> {
    let value = expect_integer(parser, message)?;
    u16::try_from(value).with_context(|| format!("{message}: {value} does not fit in u16"))
}

/// Convert up to four big-endian bytes into a packed source code.
fn bytes_to_u32(bytes: &[u8]) -> Result<u32> {
    if bytes.len() > std::mem::size_of::<u32>() {
        bail!("CMap code is wider than four bytes");
    }
    Ok(bytes.iter().fold(0u32, |value, byte| {
        value.checked_shl(8).unwrap_or(0) | u32::from(*byte)
    }))
}

/// Convert one or two big-endian bytes into a CID.
fn bytes_to_u16(bytes: &[u8]) -> Result<u16> {
    match bytes {
        [byte] => Ok(u16::from(*byte)),
        [first, second] => Ok(u16::from_be_bytes([*first, *second])),
        _ => bail!("CMap CID destination is not one or two bytes"),
    }
}

/// Compress explicit mappings into sequential ranges plus singleton entries.
fn compressed_mappings(
    mappings: &BTreeMap<u32, u16>,
) -> Result<(Vec<ParsedCidRange>, ExplicitCidChars)> {
    let mut ranges = Vec::new();
    let mut chars = Vec::new();
    let mut current: Option<ParsedCidRange> = None;

    for (code, cid) in mappings {
        if let Some(mut range) = current {
            let expected_code = range.end.checked_add(1);
            let current_len = range
                .end
                .checked_sub(range.start)
                .and_then(|len| u16::try_from(len).ok())
                .and_then(|len| range.cid_start.checked_add(len));
            let expected_cid = current_len.and_then(|value| value.checked_add(1));
            if expected_code == Some(*code) && expected_cid == Some(*cid) {
                range.end = *code;
                current = Some(range);
            } else {
                flush_compressed_mapping(range, &mut ranges, &mut chars);
                current = Some(ParsedCidRange {
                    start: *code,
                    end: *code,
                    cid_start: *cid,
                });
            }
        } else {
            current = Some(ParsedCidRange {
                start: *code,
                end: *code,
                cid_start: *cid,
            });
        }
    }

    if let Some(range) = current {
        flush_compressed_mapping(range, &mut ranges, &mut chars);
    }

    Ok((ranges, chars))
}

/// Append a completed compressed mapping run to the appropriate output bucket.
fn flush_compressed_mapping(
    range: ParsedCidRange,
    ranges: &mut Vec<ParsedCidRange>,
    chars: &mut Vec<(u32, u16)>,
) {
    if range.start == range.end {
        chars.push((range.start, range.cid_start));
    } else {
        ranges.push(range);
    }
}

/// Writes the binary table format documented in `pdf_cmap::predefined`.
#[derive(Default)]
struct TableWriter {
    bytes: Vec<u8>,
}

impl TableWriter {
    /// Write the header and every CMap, which must be sorted by name.
    fn write_table(mut self, cmaps: &[ParsedCMap]) -> Result<Vec<u8>> {
        self.bytes.extend_from_slice(b"PCMP");
        self.bytes.push(1);
        self.write_count(cmaps.len())?;
        for cmap in cmaps {
            self.write_entry(cmap, cmaps)?;
        }
        Ok(self.bytes)
    }

    /// Write one CMap's index entry followed by its body.
    fn write_entry(&mut self, cmap: &ParsedCMap, cmaps: &[ParsedCMap]) -> Result<()> {
        self.write_count(cmap.name.len())?;
        self.bytes.extend_from_slice(cmap.name.as_bytes());
        let use_cmap = match &cmap.use_cmap {
            Some(base) => cmaps
                .binary_search_by(|other| other.name.as_str().cmp(base))
                .ok()
                .and_then(|index| index.checked_add(1))
                .with_context(|| format!("{} uses missing CMap {base}", cmap.name))?,
            None => 0,
        };
        self.write_count(use_cmap)?;
        self.bytes.push(cmap.writing_mode);

        let body = TableWriter::default().write_body(cmap)?;
        self.write_count(body.len())?;
        self.bytes.extend_from_slice(&body);
        Ok(())
    }

    /// Write one CMap body: codespaces, sequential ranges, then single codes.
    fn write_body(mut self, cmap: &ParsedCMap) -> Result<Vec<u8>> {
        self.write_count(cmap.code_space_ranges.len())?;
        for range in &cmap.code_space_ranges {
            self.write_varint(range.start);
            self.write_varint(range.end);
            self.bytes.push(range.len);
        }

        let (ranges, chars) = compressed_mappings(&cmap.mappings)?;
        self.write_count(ranges.len())?;
        let mut previous_end = 0u32;
        let mut previous_cid = 0u16;
        for range in &ranges {
            self.write_varint(
                range
                    .start
                    .checked_sub(previous_end)
                    .context("CID ranges are not sorted")?,
            );
            self.write_varint(
                range
                    .end
                    .checked_sub(range.start)
                    .context("CID range ends before it starts")?,
            );
            self.write_signed_delta(previous_cid, range.cid_start);
            previous_end = range.end;
            previous_cid = range.cid_start;
        }

        self.write_count(chars.len())?;
        let mut previous_code = 0u32;
        let mut previous_cid = 0u16;
        for &(code, cid) in &chars {
            self.write_varint(
                code.checked_sub(previous_code)
                    .context("CID chars are not sorted")?,
            );
            self.write_signed_delta(previous_cid, cid);
            previous_code = code;
            previous_cid = cid;
        }
        Ok(self.bytes)
    }

    /// Write an unsigned LEB128 varint.
    fn write_varint(&mut self, mut value: u32) {
        loop {
            let low = u8::try_from(value & 0x7F).unwrap_or(0);
            value >>= 7;
            if value == 0 {
                self.bytes.push(low);
                return;
            }
            self.bytes.push(low | 0x80);
        }
    }

    /// Write an element count or byte length as a varint.
    fn write_count(&mut self, count: usize) -> Result<()> {
        self.write_varint(u32::try_from(count).context("count does not fit in u32")?);
        Ok(())
    }

    /// Write `next - previous` as a magnitude with the sign in the low bit.
    fn write_signed_delta(&mut self, previous: u16, next: u16) {
        let encoded = if next >= previous {
            u32::from(next.abs_diff(previous)) << 1
        } else {
            (u32::from(next.abs_diff(previous)) << 1) | 1
        };
        self.write_varint(encoded);
    }
}
