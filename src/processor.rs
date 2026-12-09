use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::constant::{COMPILE_COMMANDS_FILENAME, ISOLATED_DIRNAME, OUTPUT_DIRNAME};
use crate::logger::{debug, log};
use crate::utils::{normalize_url, stem_of, to_unix_separators};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Command {
    file: String,
    command: String,
    directory: String,
    #[serde(default)]
    output: String,
}

pub struct ProcessResult {
    pub success: bool,
    pub error: Option<String>,
    pub command_count: usize,
}

impl ProcessResult {
    fn ok(count: usize) -> Self {
        Self { success: true, error: None, command_count: count }
    }
    fn fail(message: impl Into<String>) -> Self {
        Self { success: false, error: Some(message.into()), command_count: 0 }
    }
}

pub struct Processor {
    root: PathBuf,
    output: PathBuf,
    /// 原始路径（含引号）-> 隔离目录中的新路径
    url_map: HashMap<String, String>,
    /// 文件基名（去扩展名）-> 已使用计数，用于同名去重
    name_map: HashMap<String, usize>,
    /// 需要物理移动的文件：源路径 -> 目标路径（仅 @ 与 /FI 依赖）
    need_process_dependence_map: HashMap<String, String>,
}

impl Processor {
    pub fn new(root: &Path) -> std::io::Result<Self> {
        let output = root.join("Build").join(ISOLATED_DIRNAME);
        if !output.exists() {
            fs::create_dir_all(&output)?;
        }
        Ok(Self {
            root: root.to_path_buf(),
            output,
            url_map: HashMap::new(),
            name_map: HashMap::new(),
            need_process_dependence_map: HashMap::new(),
        })
    }

    /// 为文件生成隔离目录中的唯一文件名：Name.ext -> Name.ext / Name_1.ext / ...
    fn get_unique_name(&mut self, url: &str) -> String {
        let filename = Path::new(url)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(url);
        let stem = stem_of(filename);
        let suffix = filename.get(stem.len()..).unwrap_or(""); // 含前导 '.'

        let final_stem = match self.name_map.get(stem) {
            Some(&idx) => {
                let next = idx + 1;
                self.name_map.insert(stem.to_string(), next);
                format!("{}_{}", stem, next)
            }
            None => {
                self.name_map.insert(stem.to_string(), 0);
                stem.to_string()
            }
        };
        format!("{}{}", final_stem, suffix)
    }

    /// 把任意引用路径映射到隔离目录中的路径（存在则复用，保证同一路径映射一致）。
    fn get_output_url(&mut self, url: &str) -> String {
        if let Some(dest) = self.url_map.get(url) {
            return dest.clone();
        }
        let next_url = normalize_url(url);
        let filename = self.get_unique_name(next_url);
        let output_url = to_unix_separators(&self.output.join(filename));
        self.url_map.insert(url.to_string(), output_url.clone());
        output_url
    }

    /// 判定某个路径是否已经在隔离目录内。
    fn is_isolated(path: &str) -> bool {
        let p = path.replace('\\', "/").to_ascii_lowercase();
        p.contains(&format!("/{}/", ISOLATED_DIRNAME.to_ascii_lowercase()))
    }

    /// 重写单个 .rsp 文件内容。
    fn process_rsp(&mut self, url: &str) -> Result<String, String> {
        let content = fs::read_to_string(url)
            .map_err(|e| format!("failed to read rsp file {}: {}", url, e))?;
        let mut output: Vec<String> = Vec::new();

        for raw_line in content.split('\n') {
            let line = raw_line.trim();
            if let Some(rest) = line.strip_prefix('@') {
                // 嵌套响应文件：重定向 + 物理移动
                let dep_url = normalize_url(rest);
                if !Self::is_isolated(dep_url) {
                    let dep_out = self.get_output_url(dep_url);
                    self.need_process_dependence_map
                        .insert(dep_url.to_string(), dep_out.clone());
                    output.push(format!("@\"{}\"", dep_out));
                } else {
                    output.push(line.to_string());
                }
            } else if let Some(rest) = line.strip_prefix("/FI") {
                // 强制包含头文件：重定向 + 物理移动
                let dep_url = normalize_url(rest);
                if !Self::is_isolated(dep_url) {
                    let dep_out = self.get_output_url(dep_url);
                    self.need_process_dependence_map
                        .insert(dep_url.to_string(), dep_out.clone());
                    output.push(format!("/FI\"{}\"", dep_out));
                } else {
                    output.push(line.to_string());
                }
            } else if let Some(rest) = line.strip_prefix("/Fo") {
                // 目标文件输出：只重定向，不移动（文件尚不存在）
                let fo_url = normalize_url(rest);
                if !Self::is_isolated(fo_url) {
                    let fo_out = self.get_output_url(fo_url);
                    output.push(format!("/Fo\"{}\"", fo_out));
                } else {
                    output.push(line.to_string());
                }
            } else if let Some(dep_url) = Self::extract_mf_path(line) {
                // 依赖文件 .d（/clang:-MF"..." 或 -MF"..."）：只重定向，不移动。
                // 这是 TypeScript 版本遗漏的一类，Rust 版本在此补齐。
                if !Self::is_isolated(dep_url) {
                    let dep_out = self.get_output_url(dep_url);
                    output.push(Self::replace_mf_path(line, &dep_out));
                } else {
                    output.push(line.to_string());
                }
            } else {
                output.push(line.to_string());
            }
        }
        Ok(output.join("\n"))
    }

    /// 从一行中提取 -MF 后面跟随的（可能带引号的）依赖文件路径。
    fn extract_mf_path(line: &str) -> Option<&str> {
        let idx = line.find("-MF")?;
        let mut rest = line[idx + 3..].trim_start();
        if let Some(stripped) = rest.strip_prefix('"') {
            let end = stripped.find('"')?;
            rest = &stripped[..end];
        } else {
            rest = rest.split_whitespace().next()?;
        }
        if rest.is_empty() {
            None
        } else {
            Some(rest)
        }
    }

    /// 将一行中的 -MF 路径替换为新路径（保留其它部分）。
    fn replace_mf_path(line: &str, new_path: &str) -> String {
        let idx = match line.find("-MF") {
            Some(i) => i,
            None => return line.to_string(),
        };
        let after = &line[idx + 3..];
        let trimmed = after.trim_start();
        let leading_ws_len = after.len() - trimmed.len();
        let value_start = idx + 3 + leading_ws_len;

        let (value_end, had_quotes) = if trimmed.starts_with('"') {
            match trimmed[1..].find('"') {
                // +1 跳过结尾的引号，返回值从闭合引号之后开始
                Some(rel) => (value_start + 1 + rel + 1, true),
                None => return line.to_string(),
            }
        } else {
            let end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
            (value_start + end, false)
        };

        let mut result = String::new();
        result.push_str(&line[..value_start]);
        if had_quotes {
            result.push('"');
            result.push_str(new_path);
            result.push('"');
        } else {
            result.push_str(new_path);
        }
        result.push_str(&line[value_end..]);
        result
    }

    /// 从编译命令字符串中提取编译器与响应文件路径。
    /// 期望形如 `clang-cl.exe @"D:/.../foo.rsp"`。
    fn split_command(command: &str) -> Option<(&str, &str)> {
        let mut parts = command.splitn(2, ' ');
        let cl = parts.next()?.trim();
        let rest = parts.next()?.trim();
        if cl.is_empty() || rest.is_empty() {
            return None;
        }
        Some((cl, rest))
    }

    pub fn run<F>(&mut self, mut progress_callback: Option<&mut F>) -> ProcessResult
    where
        F: FnMut(f64),
    {
        let commands_url = self.root.join(OUTPUT_DIRNAME).join(COMPILE_COMMANDS_FILENAME);
        if !commands_url.exists() {
            return ProcessResult::fail(format!(
                "{} not found",
                commands_url.display()
            ));
        }

        let raw = match fs::read_to_string(&commands_url) {
            Ok(s) => s,
            Err(e) => return ProcessResult::fail(format!("failed to read compile_commands.json: {}", e)),
        };
        let commands: Vec<Command> = match serde_json::from_str(&raw) {
            Ok(c) => c,
            Err(e) => return ProcessResult::fail(format!("failed to parse compile_commands.json: {}", e)),
        };
        let total = commands.len();
        if let Some(cb) = progress_callback.as_mut() {
            cb(0.2);
        }

        let mut next_commands: Vec<Command> = Vec::with_capacity(total);
        for (i, command) in commands.iter().enumerate() {
            let Some((cl, rsp_token)) = Self::split_command(&command.command) else {
                continue;
            };
            let rsp_token = rsp_token.replace('@', "");
            let rsp_url = normalize_url(&rsp_token);
            if !rsp_url.to_ascii_lowercase().ends_with(".rsp") {
                continue;
            }

            let out_rsp_url = self.get_output_url(rsp_url);
            let rsp_content = match self.process_rsp(rsp_url) {
                Ok(c) => c,
                Err(e) => {
                    log(format!("Failed to process rsp {}: {}", rsp_url, e));
                    return ProcessResult::fail(e);
                }
            };
            if let Err(e) = fs::write(&out_rsp_url, &rsp_content) {
                log(format!("Failed to write rsp file {}: {}", out_rsp_url, e));
                return ProcessResult::fail(format!("failed to write {}: {}", out_rsp_url, e));
            }

            let output = out_rsp_url.strip_suffix(".rsp").unwrap_or(&out_rsp_url).to_string();
            next_commands.push(Command {
                file: command.file.clone(),
                command: format!("{} @\"{}\"", cl, out_rsp_url),
                directory: command.directory.clone(),
                output,
            });

            if let Some(cb) = progress_callback.as_mut() {
                cb(0.2 + (i + 1) as f64 / total as f64 * 0.6);
            }
        }

        // 物理移动 @ 与 /FI 引用的依赖文件到隔离目录
        let keys: Vec<String> = self.need_process_dependence_map.keys().cloned().collect();
        for (i, source) in keys.iter().enumerate() {
            let dest = self.need_process_dependence_map.get(source).unwrap().clone();
            if Path::new(source).exists() {
                if let Err(e) = fs::rename(source, &dest) {
                    log(format!("Failed to rename file {} -> {}: {}", source, dest, e));
                    return ProcessResult::fail(format!("failed to rename {} -> {}: {}", source, dest, e));
                }
                debug(format!("moved {} -> {}", source, dest));
            }
            if let Some(cb) = progress_callback.as_mut() {
                cb(0.8 + (i + 1) as f64 / keys.len() as f64 * 0.2);
            }
        }

        let json = match serde_json::to_string_pretty(&next_commands) {
            Ok(s) => s,
            Err(e) => return ProcessResult::fail(format!("failed to serialize compile_commands.json: {}", e)),
        };
        if let Err(e) = fs::write(&commands_url, json) {
            log(format!("Failed to write compile_commands.json: {}", e));
            return ProcessResult::fail(format!("failed to write {}: {}", commands_url.display(), e));
        }
        if let Some(cb) = progress_callback.as_mut() {
            cb(1.0);
        }

        ProcessResult::ok(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_and_replace_mf() {
        let line = r#"/clang:-MD /clang:-MF"D:/proj/Intermediate/a.cpp.d""#;
        let p = Processor::extract_mf_path(line).unwrap();
        assert_eq!(p, "D:/proj/Intermediate/a.cpp.d");
        let replaced = Processor::replace_mf_path(line, "d:/proj/Build/.UnrealClang/a.d");
        assert_eq!(
            replaced,
            r#"/clang:-MD /clang:-MF"d:/proj/Build/.UnrealClang/a.d""#
        );
    }

    #[test]
    fn replace_mf_exact_e2e() {
        let line = r#"/clang:-MD /clang:-MF"D:/work/uzl-e2e/build/Foo.cpp.d""#;
        let p = Processor::extract_mf_path(line).unwrap();
        assert_eq!(p, "D:/work/uzl-e2e/build/Foo.cpp.d");
        let replaced = Processor::replace_mf_path(line, "D:/work/uzl-e2e/Build/.UnrealClang/Foo.cpp_1.d");
        assert_eq!(
            replaced,
            r#"/clang:-MD /clang:-MF"D:/work/uzl-e2e/Build/.UnrealClang/Foo.cpp_1.d""#
        );
    }

    #[test]
    fn extract_mf_unquoted() {
        let line = "-MF D:/proj/a.d -fms";
        assert_eq!(Processor::extract_mf_path(line), Some("D:/proj/a.d"));
    }

    #[test]
    fn unique_names() {
        let mut p = Processor::new(Path::new(".")).unwrap();
        // get_unique_name 每次调用都递增（去重由 url_map 负责）
        assert_eq!(p.get_unique_name("d:/x/Definitions.h"), "Definitions.h");
        assert_eq!(p.get_unique_name("d:/y/Definitions.h"), "Definitions_1.h");

        // get_output_url 对同一路径复用映射，且同名不同路径会加后缀
        let mut p2 = Processor::new(Path::new(".")).unwrap();
        let a = p2.get_output_url("d:/x/Definitions.h");
        let a2 = p2.get_output_url("d:/x/Definitions.h");
        let b = p2.get_output_url("d:/y/Definitions.h");
        assert_eq!(a, a2);
        assert!(a.ends_with("Definitions.h"));
        assert!(b.ends_with("Definitions_1.h"));
    }
}
