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

const PANE_BORDERS: [char; 3] = ['│', '┃', '║'];

fn margin(text: &str) -> usize {
    text.chars().count() - text.trim_start().chars().count()
}

/// The border of a pane drawn beside another (turbo's task list), and where the pane's text starts after it.
fn pane_of(text: &str) -> Option<(usize, usize)> {
    let border = text.chars().position(|c| PANE_BORDERS.contains(&c))?;
    let padding = text
        .chars()
        .skip(border + 1)
        .take_while(|c| c.is_whitespace())
        .count();

    Some((border, border + 1 + padding))
}

/// A wrap continues at column zero (terminal), at the box margin (a TUI that lays out its own text),
/// or past the border of a pane drawn beside another.
pub fn fold_rows(rows: &[ScreenRow], cols: usize) -> Vec<FoldedLine> {
    let mut lines = Vec::new();
    let mut open: Option<FoldedLine> = None;
    let mut edge = 0;
    let mut pane = None;
    let mut at_edge = false;

    for (index, row) in rows.iter().enumerate() {
        let length = row.text.chars().count();
        let left = margin(&row.text);
        let beside = pane_of(&row.text);

        let skip = if at_edge && beside.is_some() && beside == pane {
            beside.map(|(_, start)| start)
        } else if left == edge || (at_edge && left == 0) {
            Some(left)
        } else {
            None
        };

        match (open.as_mut(), skip.filter(|skip| length > *skip)) {
            (Some(line), Some(skip)) => {
                line.text.extend(row.text.chars().skip(skip));
                line.pieces.push(Piece {
                    row: index,
                    from: skip,
                    length: length - skip,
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
                pane = beside;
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

    #[test]
    fn rejoins_a_pane_beside_another_without_its_border() {
        let lines = fold_rows(
            &[
                row(&format!("ab   │ {}", "c".repeat(4))),
                row("     │ de"),
                row("     │ f"),
            ],
            11,
        );

        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "ab   │ ccccde");
        assert_eq!(
            lines[0].pieces[1],
            Piece {
                row: 1,
                from: 7,
                length: 2
            }
        );
        assert_eq!(lines[1].text, "     │ f");
    }
}
