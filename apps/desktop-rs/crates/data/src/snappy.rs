use crate::leveldb::varint;

const LITERAL: u8 = 0;
const COPY_1: u8 = 1;
const COPY_2: u8 = 2;
const LONG_LITERAL: usize = 60;
const MIN_COPY_1: usize = 4;

fn little_endian(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .rev()
        .fold(0, |value, byte| (value << 8) | usize::from(*byte))
}

/// Raw Snappy (not the framed format), as LevelDB compresses its table blocks.
pub fn decompress(input: &[u8]) -> Option<Vec<u8>> {
    let mut at = 0;
    let length = varint(input, &mut at)?;
    let mut out: Vec<u8> = Vec::with_capacity(length);

    while at < input.len() {
        let tag = input[at];
        at += 1;

        let (copy_length, offset) = match tag & 0b11 {
            LITERAL => {
                let mut literal = usize::from(tag >> 2);

                if literal >= LONG_LITERAL {
                    let width = literal - LONG_LITERAL + 1;
                    literal = little_endian(input.get(at..at + width)?);
                    at += width;
                }

                let end = at + literal + 1;
                out.extend_from_slice(input.get(at..end)?);
                at = end;
                continue;
            }
            COPY_1 => {
                let low = usize::from(*input.get(at)?);
                at += 1;

                (
                    MIN_COPY_1 + usize::from((tag >> 2) & 0b111),
                    (usize::from(tag >> 5) << 8) | low,
                )
            }
            COPY_2 => {
                let offset = little_endian(input.get(at..at + 2)?);
                at += 2;

                (usize::from(tag >> 2) + 1, offset)
            }
            _ => {
                let offset = little_endian(input.get(at..at + 4)?);
                at += 4;

                (usize::from(tag >> 2) + 1, offset)
            }
        };

        if offset == 0 || offset > out.len() {
            return None;
        }

        let start = out.len() - offset;

        // Copies may overlap what they produce, so bytes are taken one at a time.
        for index in 0..copy_length {
            out.push(out[start + index]);
        }
    }

    (out.len() == length).then_some(out)
}
