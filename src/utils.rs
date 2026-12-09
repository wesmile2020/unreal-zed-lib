use std::path::{Path, PathBuf};

fn is_uproject(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("uproject"))
}

/// 从给定的路径解析出 .uproject 文件：
/// - 若 path 本身就是 .uproject 文件，直接返回；
/// - 若是目录，则扫描其第一层子项中第一个 .uproject 文件。
pub fn find_uproject(url: &str) -> std::io::Result<Option<PathBuf>> {
    let path = Path::new(url);
    let meta = std::fs::metadata(path)?;

    if meta.is_file() && is_uproject(path) {
        return Ok(Some(path.to_path_buf()));
    }

    if !meta.is_dir() {
        return Ok(None);
    }

    let dirs = std::fs::read_dir(path)?;
    for item in dirs {
        let child = item?;
        if child.file_type()?.is_file() {
            let child_path = child.path();
            if is_uproject(&child_path) {
                return Ok(Some(child_path));
            }
        }
    }

    Ok(None)
}

/// 去掉包裹在路径外层的双引号，例如 `"foo.rsp"` -> `foo.rsp`。
pub fn normalize_url(url: &str) -> &str {
    let url = url.trim();
    if url.len() >= 2 && url.starts_with('"') && url.ends_with('"') {
        &url[1..url.len() - 1]
    } else {
        url
    }
}

/// 把路径中的反斜杠统一成正斜杠（编译数据库中一律使用 `/`）。
pub fn to_unix_separators(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// 去掉文件扩展名（最后一个 `.` 之后的部分）。
pub fn stem_of(filename: &str) -> &str {
    match filename.rfind('.') {
        Some(idx) if idx > 0 => &filename[..idx],
        _ => filename,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_url_strips_quotes() {
        assert_eq!(normalize_url("\"C:/a/b.rsp\""), "C:/a/b.rsp");
        assert_eq!(normalize_url("C:/a/b.rsp"), "C:/a/b.rsp");
        assert_eq!(normalize_url("  \"C:/x\"  "), "C:/x");
    }

    #[test]
    fn stem_of_file() {
        assert_eq!(stem_of("Definitions.h"), "Definitions");
        assert_eq!(stem_of("BaseDefine.cpp.obj.rsp"), "BaseDefine.cpp.obj");
        assert_eq!(stem_of("Makefile"), "Makefile");
    }
}
