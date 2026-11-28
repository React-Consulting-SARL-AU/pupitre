use modules::{Context, Outcome, Result};

use super::{HOME, SKILLS_DIR, Target};

/// Skills an earlier agent deployed, known by their own front matter: a client's skill under the same name stays.
const RETIRED_SKILLS: [(&str, &str); 1] = [("capture", "description: Show an image or a web page from this server")];

pub(super) fn retire_skills(ctx: &Context, target: &Target) -> Result<()> {
    if !target.skills {
        return Ok(());
    }

    ctx.step("retire-skills", || {
        let left = retired_left(ctx, target);
        if left.is_empty() {
            return Ok(Outcome::Skipped);
        }

        for folder in left {
            ctx.sys().remove_in(HOME, &folder, true)?;
        }

        Ok(Outcome::Done)
    })
}

/// Folders relative to dev's home, removed through the rooted primitives so a link planted there leads nowhere.
pub(super) fn retired_left(ctx: &Context, target: &Target) -> Vec<String> {
    let mut left = Vec::new();
    let home = format!("{HOME}/");

    for (name, signature) in RETIRED_SKILLS {
        for dir in [SKILLS_DIR.to_string(), format!("{}/skills", target.config_dir)] {
            let folder = format!("{}/{name}", dir.strip_prefix(&home).unwrap_or(&dir));

            let Ok(body) = ctx.sys().read_file_in(HOME, &format!("{folder}/SKILL.md")) else {
                continue;
            };

            if body.windows(signature.len()).any(|window| window == signature.as_bytes()) {
                left.push(folder);
            }
        }
    }

    left
}
