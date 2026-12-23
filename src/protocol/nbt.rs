use std::io;

use super::{invalid, PayloadReader};

const MAX_DEPTH: u8 = 32;

pub fn skip_nbt(reader: &mut PayloadReader) -> io::Result<()> {
    let kind = reader.read_u8()?;
    walk(reader, kind, 0, false, &mut String::new())
}

pub fn read_text_component(reader: &mut PayloadReader) -> io::Result<String> {
    let kind = reader.read_u8()?;
    let mut out = String::new();
    walk(reader, kind, 0, true, &mut out)?;
    Ok(out)
}

fn name<'a>(reader: &mut PayloadReader<'a>) -> io::Result<&'a [u8]> {
    let length = reader.read_i16()? as u16;
    reader.read_bytes(length as usize)
}

fn walk(
    reader: &mut PayloadReader,
    kind: u8,
    depth: u8,
    collect: bool,
    out: &mut String,
) -> io::Result<()> {
    if depth > MAX_DEPTH {
        return Err(invalid("nbt too deep"));
    }
    match kind {
        0 => Ok(()),
        1 => reader.skip(1),
        2 => reader.skip(2),
        3 | 5 => reader.skip(4),
        4 | 6 => reader.skip(8),
        7 => sized(reader, 1),
        8 => {
            let text = name(reader)?;
            if collect && !text.is_empty() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(&String::from_utf8_lossy(text));
            }
            Ok(())
        }
        9 => {
            let element = reader.read_u8()?;
            let count = reader.read_i32()?;
            for _ in 0..count.max(0) {
                if element == 0 {
                    break;
                }
                walk(reader, element, depth + 1, collect, out)?;
            }
            Ok(())
        }
        10 => loop {
            let child = reader.read_u8()?;
            if child == 0 {
                return Ok(());
            }
            let key = name(reader)?;
            let wanted =
                collect && matches!(key, b"" | b"text" | b"translate" | b"with" | b"extra");
            walk(reader, child, depth + 1, wanted, out)?;
        },
        11 => sized(reader, 4),
        12 => sized(reader, 8),
        _ => Err(invalid("unknown nbt tag")),
    }
}

fn sized(reader: &mut PayloadReader, width: usize) -> io::Result<()> {
    let count = usize::try_from(reader.read_i32()?).map_err(|_| invalid("bad nbt length"))?;
    reader.skip(count.saturating_mul(width))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_translation_keys_from_a_compound() {
        let mut bytes = vec![10, 8, 0, 9];
        bytes.extend_from_slice(b"translate");
        bytes.extend_from_slice(&[0, 4]);
        bytes.extend_from_slice(b"spam");
        bytes.extend_from_slice(&[8, 0, 5]);
        bytes.extend_from_slice(b"color");
        bytes.extend_from_slice(&[0, 3]);
        bytes.extend_from_slice(b"red");
        bytes.push(0);
        let mut reader = PayloadReader::new(&bytes);
        assert_eq!(read_text_component(&mut reader).unwrap(), "spam");
        assert_eq!(reader.remaining(), 0);
    }
}
