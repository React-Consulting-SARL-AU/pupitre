use i18n::t;
use modules::Result;
use sys::{Command, Context};

/// A disk filled to the last byte stops the engine's own journal, and every other service with it.
pub const RESERVE: i64 = 512 << 20;

pub fn free(ctx: &dyn Context, dir: &str) -> Result<i64> {
    let out = ctx.sys().run(Command::new(&["df", "-P", "-B1", dir]))?;

    let lines: Vec<&str> = out.stdout.trim().split('\n').collect();
    if lines.len() < 2 {
        return Err(format!("df {dir}: unreadable answer").into());
    }

    let fields: Vec<&str> = lines[lines.len() - 1].split_whitespace().collect();
    if fields.len() < 4 {
        return Err(format!("df {dir}: unreadable answer").into());
    }

    fields[3].parse().map_err(|_| format!("strconv.ParseInt: parsing \"{}\": invalid syntax", fields[3]).into())
}

/// freed is what the drop preceding the restore gives back; a disk df cannot read never refuses the restore.
pub fn check(ctx: &dyn Context, what: &str, dir: &str, need: i64, freed: i64) -> Result<()> {
    let free = match free(ctx, dir) {
        Ok(free) => free,
        Err(error) => {
            ctx.log(&format!("free space on {dir} unknown, restore of {what} goes on: {error}"));

            return Ok(());
        }
    };

    if free + freed >= need + RESERVE {
        return Ok(());
    }

    Err(t!("backup.restore.room", what, gigabytes(need + RESERVE), dir, gigabytes(free + freed)).into())
}

fn gigabytes(bytes: i64) -> String {
    format!("{:.1}", bytes as f64 / (1u64 << 30) as f64)
}

#[cfg(test)]
mod tests;
