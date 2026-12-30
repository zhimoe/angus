use super::args::expand_placeholders;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillSource {
    Project,
    User,
    Extra,
}

impl SkillSource {
    pub fn as_str(self) -> &'static str {
        match self {
            SkillSource::Project => "project",
            SkillSource::User => "user",
            SkillSource::Extra => "extra",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub body: String,
    pub path: PathBuf,
    pub source: SkillSource,
    pub disable_model_invocation: bool,
    pub allowed_tools: Option<Vec<String>>,
}

#[derive(Clone, Debug)]
pub struct SkillExpansion {
    pub skill: Skill,
    pub content: String,
    pub resources: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SkillRegistry {
    skills: Vec<Skill>,
}

impl SkillRegistry {
    /// Discover skills. Precedence: project dirs → user dirs → extra dirs; the
    /// first skill with a given name wins.
    pub fn discover(workspace: &Path, home: Option<&Path>, extra_dirs: &[PathBuf]) -> Self {
        let mut roots: Vec<(PathBuf, SkillSource)> = Vec::new();
        for rel in [
            ".angus/skills",
            ".agents/skills",
            ".claude/skills",
            ".codex/skills",
        ] {
            roots.push((workspace.join(rel), SkillSource::Project));
        }
        if let Some(home) = home {
            for rel in [
                ".angus/skills",
                ".agents/skills",
                ".claude/skills",
                ".codex/skills",
            ] {
                roots.push((home.join(rel), SkillSource::User));
            }
        }
        for dir in extra_dirs {
            roots.push((dir.clone(), SkillSource::Extra));
        }
        Self::from_roots(&roots)
    }

    pub fn from_roots(roots: &[(PathBuf, SkillSource)]) -> Self {
        let mut skills: Vec<Skill> = Vec::new();
        for (root, source) in roots {
            for file in find_skill_files(root) {
                if let Some(skill) = parse_skill_file(&file, *source) {
                    if skills
                        .iter()
                        .any(|s| s.name.eq_ignore_ascii_case(&skill.name))
                    {
                        continue;
                    }
                    skills.push(skill);
                }
            }
        }
        Self { skills }
    }

    pub fn skills(&self) -> &[Skill] {
        &self.skills
    }

    pub fn get(&self, name: &str) -> Option<&Skill> {
        self.skills.iter().find(|s| s.name == name).or_else(|| {
            self.skills
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(name))
        })
    }

    /// Catalog injected into the system prompt: name, description and path only.
    pub fn catalog_prompt(&self) -> String {
        let visible: Vec<&Skill> = self
            .skills
            .iter()
            .filter(|s| !s.disable_model_invocation)
            .collect();
        if visible.is_empty() {
            return String::new();
        }
        let mut s = String::from(
            "Skills are instruction packages. When a task matches a skill, call the `use_skill` tool with its name (and optional args) to load its full instructions before acting.\n\n",
        );
        for skill in visible {
            s.push_str(&format!(
                "- `{}`: {} (path: {})\n",
                skill.name,
                skill.description,
                skill.path.display()
            ));
        }
        s
    }

    pub fn expand(&self, name: &str, args: &str) -> Result<SkillExpansion, String> {
        let skill = self
            .get(name)
            .ok_or_else(|| format!("unknown skill `{name}`"))?
            .clone();
        let content = expand_placeholders(&skill.body, args);
        let resources = list_resources(&skill.path);
        Ok(SkillExpansion {
            skill,
            content,
            resources,
        })
    }
}

fn find_skill_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if !root.is_dir() {
        return out;
    }
    let direct = root.join("SKILL.md");
    if direct.is_file() {
        out.push(direct);
    }
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 4 {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut names: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| !p.is_symlink() && p.is_dir() && !is_hidden(p))
            .collect();
        names.sort();
        for sub in names.into_iter().rev() {
            let skill_md = sub.join("SKILL.md");
            if skill_md.is_file() {
                out.push(skill_md);
            } else {
                stack.push((sub, depth + 1));
            }
        }
    }
    out.sort();
    out
}

fn is_hidden(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.starts_with('.') && n != ".angus" && n != ".agents")
        .unwrap_or(false)
}

/// Parse a `SKILL.md` file. Returns `None` if it cannot be read or has no usable body.
pub fn parse_skill_file(path: &Path, source: SkillSource) -> Option<Skill> {
    let text = fs::read_to_string(path).ok()?;
    let (front, body) = split_frontmatter(&text);
    let mut meta = parse_frontmatter(front)?;
    let dir_name = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("skill")
        .to_string();
    let name = meta
        .scalars
        .remove("name")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(dir_name);
    let body_trimmed = body.trim();
    let description = meta
        .scalars
        .remove("description")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            body_trimmed
                .lines()
                .find(|l| !l.trim().is_empty())
                .map(|l| l.trim().chars().take(160).collect())
                .unwrap_or_default()
        });
    let disable = meta
        .scalars
        .get("disable-model-invocation")
        .or_else(|| meta.scalars.get("disable_model_invocation"))
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "yes" | "1"))
        .unwrap_or(false);
    let allowed_tools = meta
        .lists
        .remove("allowed-tools")
        .or_else(|| meta.lists.remove("allowed_tools"))
        .or_else(|| {
            meta.scalars
                .get("allowed-tools")
                .or_else(|| meta.scalars.get("allowed_tools"))
                .map(|v| split_allowed_tools(v))
        });
    Some(Skill {
        name,
        description,
        body: body_trimmed.to_string(),
        path: path.to_path_buf(),
        source,
        disable_model_invocation: disable,
        allowed_tools,
    })
}

#[derive(Default)]
struct FrontmatterFields {
    scalars: std::collections::HashMap<String, String>,
    lists: std::collections::HashMap<String, Vec<String>>,
}

/// Split a scalar `allowed-tools` value on commas or whitespace while keeping
/// parenthesized tool specs like `Bash(git status)` intact.
fn split_allowed_tools(raw: &str) -> Vec<String> {
    let trimmed = raw.trim().trim_start_matches('[').trim_end_matches(']');
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut paren_depth = 0usize;
    let mut quote: Option<char> = None;
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        let item = cur.trim().trim_matches('"').trim_matches('\'').trim();
        if !item.is_empty() {
            out.push(item.to_string());
        }
        cur.clear();
    };
    for ch in trimmed.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => {
                paren_depth += 1;
                cur.push(ch);
            }
            ')' => {
                paren_depth = paren_depth.saturating_sub(1);
                cur.push(ch);
            }
            ',' | ' ' | '\t' | '\n' if paren_depth == 0 => flush(&mut cur, &mut out),
            _ => cur.push(ch),
        }
    }
    flush(&mut cur, &mut out);
    out
}

fn split_frontmatter(text: &str) -> (Option<&str>, &str) {
    let stripped = text.strip_prefix('\u{feff}').unwrap_or(text);
    if let Some(rest) = stripped
        .strip_prefix("---\n")
        .or_else(|| stripped.strip_prefix("---\r\n"))
    {
        let mut idx = 0usize;
        for line in rest.split_inclusive('\n') {
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed == "---" || trimmed == "..." {
                let front = &rest[..idx];
                let body = &rest[idx + line.len()..];
                return (Some(front), body);
            }
            idx += line.len();
        }
    }
    (None, stripped)
}

fn parse_frontmatter(front: Option<&str>) -> Option<FrontmatterFields> {
    #[derive(Clone, Copy)]
    enum BlockStyle {
        Literal,
        Folded,
    }

    let mut fields = FrontmatterFields::default();
    let Some(front) = front.filter(|s| !s.trim().is_empty()) else {
        return Some(fields);
    };

    let mut current_list_key: Option<String> = None;
    let mut current_block: Option<(String, BlockStyle, Option<usize>, Vec<String>)> = None;

    let flush_block = |block: &mut Option<(String, BlockStyle, Option<usize>, Vec<String>)>,
                       fields: &mut FrontmatterFields| {
        let Some((key, style, _, mut lines)) = block.take() else {
            return;
        };
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        let value = match style {
            BlockStyle::Literal => lines.join("\n"),
            BlockStyle::Folded => {
                let mut out = String::new();
                for (i, line) in lines.iter().enumerate() {
                    if line.is_empty() {
                        out.push('\n');
                    } else {
                        if i > 0 && !out.is_empty() && !out.ends_with('\n') {
                            out.push(' ');
                        }
                        out.push_str(line);
                    }
                }
                out
            }
        };
        fields.scalars.insert(key, value);
    };

    for raw_line in front.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();

        if let Some((_, _, base_indent, buf)) = &mut current_block {
            if trimmed.is_empty() {
                buf.push(String::new());
                continue;
            }
            let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
            if indent > 0 {
                let base = *base_indent.get_or_insert(indent);
                let content = if indent >= base {
                    &line[base..]
                } else {
                    trimmed
                };
                buf.push(content.to_string());
                continue;
            }
            flush_block(&mut current_block, &mut fields);
        }

        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        if let Some(k) = &current_list_key {
            let is_indented = line.starts_with(' ') || line.starts_with('\t');
            if let Some(item) = trimmed
                .strip_prefix("- ")
                .or_else(|| (trimmed == "-").then_some(""))
            {
                let clean = parse_yaml_scalar(item);
                if !clean.is_empty() {
                    fields.lists.entry(k.clone()).or_default().push(clean);
                }
                continue;
            }
            if is_indented {
                continue;
            }
        }
        current_list_key = None;

        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        let val = v.trim();
        if val.is_empty() || val.starts_with('#') {
            current_list_key = Some(key);
        } else if matches!(val, "|" | "|-" | "|+") {
            current_block = Some((key, BlockStyle::Literal, None, Vec::new()));
        } else if matches!(val, ">" | ">-" | ">+") {
            current_block = Some((key, BlockStyle::Folded, None, Vec::new()));
        } else if let Some(list) = parse_yaml_flow_list(val) {
            fields.lists.insert(key, list);
        } else {
            fields.scalars.insert(key, parse_yaml_scalar(val));
        }
    }

    flush_block(&mut current_block, &mut fields);
    Some(fields)
}

fn strip_yaml_inline_comment(s: &str) -> &str {
    let bytes = s.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return s[..i].trim_end();
        }
    }
    s.trim_end()
}

fn parse_yaml_scalar(raw: &str) -> String {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '"' => return out,
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => break,
                },
                _ => out.push(ch),
            }
        }
        return out;
    }
    if let Some(rest) = s.strip_prefix('\'') {
        let mut out = String::new();
        let mut chars = rest.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    out.push('\'');
                } else {
                    return out;
                }
            } else {
                out.push(ch);
            }
        }
        return out;
    }
    strip_yaml_inline_comment(s).to_string()
}

fn parse_yaml_flow_list(raw: &str) -> Option<Vec<String>> {
    let trimmed = strip_yaml_inline_comment(raw.trim());
    let inner = trimmed.strip_prefix('[')?.strip_suffix(']')?;
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escape = false;
    for ch in inner.chars() {
        if let Some(q) = quote {
            cur.push(ch);
            if q == '"' && escape {
                escape = false;
            } else if q == '"' && ch == '\\' {
                escape = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                cur.push(ch);
            }
            ',' => {
                let item = parse_yaml_scalar(&cur);
                if !item.is_empty() {
                    items.push(item);
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let last = parse_yaml_scalar(&cur);
    if !last.is_empty() {
        items.push(last);
    }
    Some(items)
}

fn list_resources(skill_md: &Path) -> Vec<String> {
    let Some(dir) = skill_md.parent() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            if p.is_symlink() {
                continue;
            } else if p.is_dir() {
                stack.push(p);
            } else if p.file_name().and_then(|n| n.to_str()) != Some("SKILL.md")
                && let Ok(rel) = p.strip_prefix(dir)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out.truncate(100);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[test]
    fn discovers_project_and_user_skills_with_precedence() {
        let ws = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        write(
            &ws.path().join(".angus/skills/deploy/SKILL.md"),
            "---\nname: deploy\ndescription: Project deploy steps\nallowed-tools: [shell, read]\n---\nDeploy with $ARGUMENTS to $env. See scripts/run.sh.",
        );
        write(
            &ws.path()
                .join(".agents/skills/nested/group/review/SKILL.md"),
            "---\nname: review\ndescription: Code review\n---\nReview it.\n",
        );
        write(
            &home.path().join(".angus/skills/deploy/SKILL.md"),
            "---\nname: deploy\ndescription: User deploy (shadowed)\n---\nuser body",
        );
        write(
            &home.path().join(".angus/skills/hidden/SKILL.md"),
            "---\nname: hidden\ndescription: Not auto\n---\nSecret.",
        );
        let reg = SkillRegistry::discover(ws.path(), Some(home.path()), &[]);
        assert_eq!(reg.skills().len(), 3);
        let deploy = reg.get("deploy").unwrap();
        assert_eq!(deploy.description, "Project deploy steps");
        assert_eq!(deploy.source, SkillSource::Project);
        assert_eq!(
            deploy.allowed_tools.as_ref().unwrap(),
            &vec!["shell".to_string(), "read".to_string()]
        );
        assert!(reg.get("review").is_some());
        let catalog = reg.catalog_prompt();
        assert!(catalog.contains("`deploy`"));
        assert!(!catalog.contains("Deploy with"));
    }

    #[test]
    fn expands_arguments_and_lists_resources() {
        let ws = tempfile::tempdir().unwrap();
        write(
            &ws.path().join(".angus/skills/deploy/SKILL.md"),
            "---\nname: deploy\ndescription: Deploy\n---\nDeploy to $1 in $env with $ARGUMENTS.",
        );
        write(
            &ws.path().join(".angus/skills/deploy/scripts/run.sh"),
            "echo hi",
        );
        let reg = SkillRegistry::discover(ws.path(), None, &[]);
        let exp = reg.expand("deploy", "prod env=eu-west").unwrap();
        assert_eq!(
            exp.content,
            "Deploy to prod in eu-west with prod env=eu-west."
        );
        assert_eq!(exp.resources, vec!["scripts/run.sh".to_string()]);
        assert!(reg.expand("missing", "").is_err());
    }

    #[test]
    fn frontmatter_handles_numeric_disable_parenthesized_tools_and_unquoted_colons() {
        let ws = tempfile::tempdir().unwrap();
        write(
            &ws.path().join(".angus/skills/strict/SKILL.md"),
            "---\nname: strict\ndescription: Strict check\ndisable-model-invocation: 1\nallowed-tools:\n  - Bash(git status)\n  - Read\n---\nBody.\n",
        );
        write(
            &ws.path().join(".angus/skills/colon/SKILL.md"),
            "---\nname: colon\ndescription: Lint: run checks: fast\nallowed-tools: Bash(git diff), Read\n---\nColon body.\n",
        );
        let reg = SkillRegistry::discover(ws.path(), None, &[]);
        let strict = reg.get("strict").expect("strict skill parsed");
        assert!(strict.disable_model_invocation);
        assert_eq!(
            strict.allowed_tools.as_deref(),
            Some(&["Bash(git status)".to_string(), "Read".to_string()][..])
        );
        let colon = reg.get("colon").expect("unquoted colon skill parsed");
        assert_eq!(colon.description, "Lint: run checks: fast");
        assert_eq!(
            colon.allowed_tools.as_deref(),
            Some(&["Bash(git diff)".to_string(), "Read".to_string()][..])
        );
    }

    #[test]
    fn frontmatter_handles_quotes_comments_flow_lists_and_block_scalars() {
        let ws = tempfile::tempdir().unwrap();
        write(
            &ws.path().join(".angus/skills/quoted/SKILL.md"),
            "---\nname: \"quoted\" # trailing comment\ndescription: >-\n  First line\n  second line\nallowed-tools: [\"Bash(git status, -s)\", 'Read'] # tools\n---\nBody.\n",
        );
        write(
            &ws.path().join(".angus/skills/literal/SKILL.md"),
            "---\nname: 'it''s-literal'\ndescription: |\n  Line 1\n  Line 2\nallowed-tools:\n- read\n- edit\n---\nBody.\n",
        );
        let reg = SkillRegistry::discover(ws.path(), None, &[]);
        let quoted = reg.get("quoted").expect("quoted skill parsed");
        assert_eq!(quoted.description, "First line second line");
        assert_eq!(
            quoted.allowed_tools.as_deref(),
            Some(&["Bash(git status, -s)".to_string(), "Read".to_string()][..])
        );
        let literal = reg.get("it's-literal").expect("literal skill parsed");
        assert_eq!(literal.description, "Line 1\nLine 2");
        assert_eq!(
            literal.allowed_tools.as_deref(),
            Some(&["read".to_string(), "edit".to_string()][..])
        );
    }
}
