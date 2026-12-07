use modules::{Context, Outcome, Result};

use super::{HOME, SKILLS_DIR, Target};

/// Skills an earlier agent deployed, known by their own front matter: a client's skill under the same name stays.
const RETIRED_SKILLS: [(&str, &str); 6] = [
    ("capture", "description: Show an image or a web page from this server"),
    ("branch", "name: branch\ndescription: Move the work in progress onto a new git branch"),
    ("pr", "name: pr\ndescription: Open a GitHub pull request for the current branch with gh"),
    ("project-env", "name: project-env\ndescription: The PUPITRE_* environment variables every project"),
    ("server-dev", "name: server-dev\ndescription: Drive the projects of this development server"),
    ("ship", "name: ship\ndescription: Commit and push the work in progress on the current branch"),
];

/// Subagents laid as loose files before the `ppt` plugin carried them, relative to the client's configuration folder.
const RETIRED_SUBAGENTS: [(&str, &str); 1] =
    [("agents/git-shipper.md", "name: git-shipper\ndescription: Stages, commits and pushes the current work.")];

pub(super) fn retire_skills(ctx: &Context, target: &Target) -> Result<()> {
    if !target.skills {
        return Ok(());
    }

    ctx.step("retire-skills", || {
        let left = retired_left(ctx, target);
        if left.is_empty() {
            return Ok(Outcome::Skipped);
        }

        for (path, recursive) in left {
            ctx.sys().remove_in(HOME, &path, recursive)?;
        }

        Ok(Outcome::Done)
    })
}

/// Paths relative to dev's home, each with whether it is a folder, removed through the rooted primitives so a link planted there leads nowhere.
pub(super) fn retired_left(ctx: &Context, target: &Target) -> Vec<(String, bool)> {
    let home = format!("{HOME}/");
    let relative = |path: &str| path.strip_prefix(&home).unwrap_or(path).to_string();
    let signed = |file: &str, signature: &str| {
        ctx.sys().read_file_in(HOME, file).is_ok_and(|body| body.windows(signature.len()).any(|window| window == signature.as_bytes()))
    };

    let mut left = Vec::new();

    for (name, signature) in RETIRED_SKILLS {
        for dir in [SKILLS_DIR.to_string(), format!("{}/skills", target.config_dir)] {
            let folder = relative(&format!("{dir}/{name}"));

            if signed(&format!("{folder}/SKILL.md"), signature) {
                left.push((folder, true));
            }
        }
    }

    if target.plugin {
        for (file, signature) in RETIRED_SUBAGENTS {
            let path = relative(&format!("{}/{file}", target.config_dir));

            if signed(&path, signature) {
                left.push((path, false));
            }
        }
    }

    left
}
