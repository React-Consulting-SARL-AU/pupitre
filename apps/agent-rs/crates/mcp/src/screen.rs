const ESCAPE: char = '\x1b';
const BELL: char = '\x07';
const TAB_STOP: usize = 8;

/// A process under tmux believes it writes to a terminal: Gradle, npm or cargo redraw their progress in place,
/// so the log holds every frame and its cursor moves. The model reads the last frame, as a screen would show it.
pub fn plain<S: AsRef<str>>(lines: &[S]) -> Vec<String> {
    let joined: Vec<&str> = lines.iter().map(AsRef::as_ref).collect();
    let mut view = Screen::default();

    view.write(&joined.join("\n").chars().collect::<Vec<char>>());

    view.lines()
}

#[derive(Default)]
struct Screen {
    rows: Vec<Vec<char>>,
    row: usize,
    col: usize,
}

impl Screen {
    fn write(&mut self, input: &[char]) {
        let mut at = 0;

        while at < input.len() {
            match input[at] {
                '\n' => self.move_to(self.row as i64 + 1, 0),
                '\r' => self.col = 0,
                '\x08' => self.col = self.col.saturating_sub(1),
                '\t' => {
                    self.put(' ');

                    while !self.col.is_multiple_of(TAB_STOP) {
                        self.put(' ');
                    }
                }
                ESCAPE => at = self.sequence(input, at + 1),
                char if char >= ' ' => self.put(char),
                _ => {}
            }

            at += 1;
        }
    }

    /// Returns the index of the sequence's last char.
    fn sequence(&mut self, input: &[char], at: usize) -> usize {
        match input.get(at) {
            None => at,
            Some('[') => self.control(input, at + 1),
            Some(']') => operating_command_end(input, at + 1),
            Some('(' | ')' | '#') => at + 1,
            Some(_) => at,
        }
    }

    fn control(&mut self, input: &[char], start: usize) -> usize {
        let mut at = start;

        while at < input.len() && !('@'..='~').contains(&input[at]) {
            at += 1;
        }

        if at >= input.len() {
            return at;
        }

        let parameters: String = input[start..at].iter().collect();
        if parameters.starts_with('?') {
            return at;
        }

        let count = first_number(&parameters, 1).max(1);
        let (row, col) = (self.row as i64, self.col as i64);

        match input[at] {
            'A' => self.move_to(row - count, self.col),
            'B' => self.move_to(row + count, self.col),
            'C' => self.col = (col + count) as usize,
            'D' => self.col = (col - count).max(0) as usize,
            'E' => self.move_to(row + count, 0),
            'F' => self.move_to(row - count, 0),
            'G' => self.col = (count - 1) as usize,
            'K' => self.erase_line(first_number(&parameters, 0)),
            'J' => self.erase_below(first_number(&parameters, 0)),
            _ => {}
        }

        at
    }

    fn move_to(&mut self, row: i64, col: usize) {
        self.row = row.max(0) as usize;
        self.col = col;

        while self.rows.len() <= self.row {
            self.rows.push(Vec::new());
        }
    }

    fn put(&mut self, char: char) {
        self.move_to(self.row as i64, self.col);

        let line = &mut self.rows[self.row];
        while line.len() <= self.col {
            line.push(' ');
        }

        line[self.col] = char;
        self.col += 1;
    }

    fn erase_line(&mut self, mode: i64) {
        self.move_to(self.row as i64, self.col);

        let line = &mut self.rows[self.row];

        match mode {
            0 => line.truncate(self.col),
            1 => line.iter_mut().take(self.col + 1).for_each(|cell| *cell = ' '),
            _ => line.clear(),
        }
    }

    fn erase_below(&mut self, mode: i64) {
        if mode != 0 {
            return;
        }

        self.erase_line(0);
        self.rows.truncate(self.row + 1);
    }

    /// Blank runs left by erased frames read as one empty line.
    fn lines(&self) -> Vec<String> {
        let mut plain: Vec<String> = Vec::with_capacity(self.rows.len());
        let mut blank = true;

        for row in &self.rows {
            let line = row.iter().collect::<String>().trim_end_matches(' ').to_string();

            if line.is_empty() && blank {
                continue;
            }

            blank = line.is_empty();
            plain.push(line);
        }

        if plain.last().is_some_and(String::is_empty) {
            plain.pop();
        }

        plain
    }
}

fn operating_command_end(input: &[char], from: usize) -> usize {
    let mut at = from;

    while at < input.len() {
        if input[at] == BELL {
            return at;
        }

        if input[at] == ESCAPE && input.get(at + 1) == Some(&'\\') {
            return at + 1;
        }

        at += 1;
    }

    at
}

/// Go's strconv.Atoi on the first parameter: a sign, then ASCII digits, else the fallback.
fn first_number(parameters: &str, fallback: i64) -> i64 {
    let first = parameters.split(';').next().unwrap_or_default();
    let digits = first.strip_prefix(['+', '-']).unwrap_or(first);

    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return fallback;
    }

    first.parse().unwrap_or(fallback)
}

#[cfg(test)]
mod tests;
