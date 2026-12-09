use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::constant::DEFAULT_COMPILER;
use crate::logger::debug;

/// 运行一个外部命令，返回其 Output。
fn run_command(program: &str, args: &[&str]) -> std::io::Result<Output> {
    debug(&format!("run command: {} {}", program, args.join(" ")));
    Command::new(program).args(args).output()
}

/// 校验 UBT 路径是否可用：要求 `--help` 能正常退出。
pub fn valid_ubt_path(ubt: &str) -> bool {
    match run_command(ubt, &["--help"]) {
        Ok(output) => output.status.success(),
        Err(_) => false,
    }
}

/// 调用 UnrealBuildTool 生成 Clang 编译数据库。
///
/// - `uproject`：.uproject 文件路径
/// - `ubt`：UnrealBuildTool 可执行文件路径或命令名
/// - `compiler`：编译器名（如 Clang）
/// - `compiler_version`：可选编译器版本
pub fn generate_clang_database(
    uproject: &Path,
    ubt: &str,
    compiler: &str,
    compiler_version: Option<&str>,
) -> Result<PathBuf, String> {
    let root = uproject
        .parent()
        .ok_or_else(|| format!("cannot resolve project root from {}", uproject.display()))?;

    let project_name = uproject
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "cannot resolve .uproject file name".to_string())?;

    let output_dir = root.join(crate::constant::OUTPUT_DIRNAME);
    std::fs::create_dir_all(&output_dir)
        .map_err(|e| format!("failed to create output dir {}: {}", output_dir.display(), e))?;

    let target = format!("{}Editor Win64 Development", project_name);
    let mut args: Vec<String> = vec![
        "-mode=GenerateClangDatabase".to_string(),
        format!("-project={}", uproject.display()),
        format!("-Target={}", target),
        format!("-OutputDir={}", output_dir.display()),
        format!("-Compiler={}", compiler),
    ];
    if let Some(version) = compiler_version.filter(|v| !v.is_empty()) {
        args.push(format!("-CompilerVersion={}", version));
    }

    let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run_command(ubt, &args_ref)
        .map_err(|e| format!("failed to run UnrealBuildTool '{}': {}", ubt, e))?;

    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        debug(&format!("UnrealBuildTool output:\n{}", stdout));
        Ok(output_dir.join(crate::constant::COMPILE_COMMANDS_FILENAME))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        Err(format!(
            "UnrealBuildTool failed (exit {:?}):\n{}{}",
            output.status.code(),
            stderr,
            stdout
        ))
    }
}

/// 调用 UnrealBuildTool 的 `-vscode` 模式，生成 VS Code 的 .code-workspace 调试配置。
///
/// 等价于：
/// `UnrealBuildTool -vscode -project="<uproject>" -game -engine -progress -rocket`
///
/// 返回生成的 .code-workspace 文件路径。
pub fn generate_vscode_config(uproject: &Path, ubt: &str) -> Result<PathBuf, String> {
    let root = uproject
        .parent()
        .ok_or_else(|| format!("cannot resolve project root from {}", uproject.display()))?;

    let args: Vec<String> = vec![
        "-vscode".to_string(),
        format!("-project={}", uproject.display()),
        "-game".to_string(),
        "-engine".to_string(),
        "-progress".to_string(),
        "-rocket".to_string(),
    ];
    let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run_command(ubt, &args_ref)
        .map_err(|e| format!("failed to run UnrealBuildTool '{}': {}", ubt, e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "UnrealBuildTool -vscode failed (exit {:?}):\n{}{}",
            output.status.code(),
            stderr,
            stdout
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    debug(&format!("UnrealBuildTool -vscode output:\n{}", stdout));

    let project_name = uproject
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "cannot resolve .uproject file name".to_string())?;
    let workspace = root.join(format!(
        "{}{}",
        project_name,
        crate::constant::VSCODE_WORKSPACE_SUFFIX
    ));
    if !workspace.exists() {
        return Err(format!(
            "{}: {}",
            crate::constant::NO_WORKSPACE_TIP,
            workspace.display()
        ));
    }
    Ok(workspace)
}

/// 解析编译器名：为空则使用默认值。
pub fn resolve_compiler(value: Option<&str>) -> String {
    let v = value.unwrap_or(DEFAULT_COMPILER);
    if v.is_empty() {
        DEFAULT_COMPILER.to_string()
    } else {
        v.to_string()
    }
}
