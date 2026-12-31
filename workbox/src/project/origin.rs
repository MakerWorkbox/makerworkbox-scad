pub(crate) fn parts(url: &str) -> Result<(String, &str), String> {
    let invalid = "Paste a GitHub file link with a full 40-character commit ID. Press Y on GitHub to create a permanent link.";
    let mut it = url
        .strip_prefix("https://github.com/")
        .ok_or(invalid)?
        .splitn(5, '/');
    let owner = it.next().ok_or(invalid)?;
    let repo = it.next().ok_or(invalid)?;
    let kind = it.next().ok_or(invalid)?;
    let revision = it.next().ok_or(invalid)?;
    let entry = it.next().ok_or(invalid)?;
    if url.len() > 2048
        || kind != "blob"
        || revision.len() != 40
        || !revision.bytes().all(|b| b.is_ascii_hexdigit())
        || [owner, repo].iter().any(|s| {
            s.is_empty()
                || s.starts_with('.')
                || !s
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        })
        || entry.contains(['?', '#', '%', '\\'])
        || !entry.to_ascii_lowercase().ends_with(".scad")
    {
        return Err(invalid.into());
    }
    customizer_runtime::dependencies(entry, &[])?;
    Ok((
        format!("https://raw.githubusercontent.com/{owner}/{repo}/{revision}"),
        entry,
    ))
}
