/// One screen row as read: its text and the columns it occupies, margin included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenRow {
    pub text: String,
    pub width: usize,
}

/// Where a piece of a folded line sits: its row, and its first character and length in that row's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub row: usize,
    pub from: usize,
    pub length: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldedLine {
    pub text: String,
    pub pieces: Vec<Piece>,
}

fn margin(text: &str) -> usize {
    text.chars().count() - text.trim_start().chars().count()
}

/// A wrap continues at column zero (terminal) or at the box margin (a TUI that lays out its own text).
pub fn fold_rows(rows: &[ScreenRow], cols: usize) -> Vec<FoldedLine> {
    let mut lines = Vec::new();
    let mut open: Option<FoldedLine> = None;
    let mut edge = 0;
    let mut at_edge = false;

    for (index, row) in rows.iter().enumerate() {
        let length = row.text.chars().count();
        let left = margin(&row.text);
        let continues = length > left && (left == edge || (at_edge && left == 0));

        match open.as_mut() {
            Some(line) if continues => {
                line.text.extend(row.text.chars().skip(left));
                line.pieces.push(Piece {
                    row: index,
                    from: left,
                    length: length - left,
                });
            }
            _ => {
                lines.extend(open.take());
                open = Some(FoldedLine {
                    text: row.text.clone(),
                    pieces: vec![Piece {
                        row: index,
                        from: 0,
                        length,
                    }],
                });
                edge = left;
            }
        }

        at_edge = row.width == cols;

        if !at_edge && row.width + edge != cols {
            lines.extend(open.take());
        }
    }

    lines.extend(open);

    lines
}

/// The row and character a position in the folded text comes from.
pub fn locate(line: &FoldedLine, offset: usize) -> Option<(usize, usize)> {
    let mut passed = 0;

    for piece in &line.pieces {
        if offset < passed + piece.length {
            return Some((piece.row, piece.from + offset - passed));
        }

        passed += piece.length;
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(text: &str) -> ScreenRow {
        ScreenRow {
            text: text.into(),
            width: text.chars().count(),
        }
    }

    #[test]
    fn keeps_where_each_piece_of_a_wrapped_line_came_from() {
        let full = "a".repeat(10);
        let lines = fold_rows(&[row(&full), row("  bc"), row("d")], 10);

        assert_eq!(lines.len(), 3);

        let framed = fold_rows(
            &[row(&format!(" {}", "a".repeat(8))), row(" bc"), row("d")],
            10,
        );

        assert_eq!(framed[0].text, format!(" {}bc", "a".repeat(8)));
        assert_eq!(
            framed[0].pieces[1],
            Piece {
                row: 1,
                from: 1,
                length: 2
            }
        );
        assert_eq!(locate(&framed[0], 9), Some((1, 1)));
        assert_eq!(locate(&framed[0], 11), None);
    }
}
