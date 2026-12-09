mod constant;
mod debug;
mod logger;
mod processor;
mod ubt;
mod utils;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use constant::{DEFAULT_UBT, ENV_UBT, NO_UBT_TIP, NO_UPROJECT_TIP, OUTPUT_DIRNAME};
use logger::{debug, error, log, set_verbose};
use processor::Processor;
use utils::{find_uproject, to_unix_separators};

const USAGE: &str = "\
Usage:
  unreal-zed-lib <path> <command> [options]

Commands:
  -generate_clang    Locate .uproject under <path>, run UnrealBuildTool to
                     generate the Clang compilation database, then isolate
                     Clang intermediate products into Build/.UnrealClang.
  -generate_debug    Locate .uproject under <path>, run UnrealBuildTool -vscode
                     to generate the VS Code workspace, convert it into Zed
                     tasks.json / debug.json, and drop the engine folder from
                     the workspace.

Options:
  --ubt <path>              UnrealBuildTool path or command (default: env
                            UNREAL_BUILD_TOOL, else UnrealBuildTool from PATH)
  --compiler <name>         [generate_clang] Compiler passed via -Compiler (default: Clang)
  --compiler-version <ver>  [generate_clang] Optional compiler version
  -v, --verbose             Print verbose logs
  -h, --help                Show this help

Examples:
  unreal-zed-lib d:/work/code/unreal_project -generate_clang
  unreal-zed-lib d:/work/code/unreal_project -generate_debug --ubt \"D:/UE_5.7/Engine/Build/BatchFiles/UnrealBuildTool.exe\"";

#[derive(Debug)]
struct Cli {
    path: String,
    command: String,
    ubt: Option<String>,
    compiler: Option<String>,
    compiler_version: Option<String>,
    verbose: bool,
}

fn parse_args(args: &[String]) -> Result<Cli, String> {
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        return Err(String::new()); // 空字符串表示打印帮助
    }

    let mut cli = Cli {
        path: String::new(),
        command: String::new(),
        ubt: None,
        compiler: None,
        compiler_version: None,
        verbose: false,
    };

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "-generate_clang" | "-generate_debug" => cli.command = arg.clone(),
            "-v" | "--verbose" => cli.verbose = true,
            "--ubt" | "--compiler" | "--compiler-version" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| format!("missing value for {}", arg))?
                    .clone();
                match arg.as_str() {
                    "--ubt" => cli.ubt = Some(value),
                    "--compiler" => cli.compiler = Some(value),
                    "--compiler-version" => cli.compiler_version = Some(value),
                    _ => unreachable!(),
                }
            }
            a if a.starts_with('-') => return Err(format!("unknown option: {}", a)),
            a => {
                if cli.path.is_empty() {
                    cli.path = a.to_string();
                } else {
                    return Err(format!("unexpected argument: {}", a));
                }
            }
        }
        i += 1;
    }

    if cli.path.is_empty() {
        return Err("missing <path>".to_string());
    }
    if cli.command.is_empty() {
        return Err(
            "missing command, expected -generate_clang or -generate_debug".to_string(),
        );
    }
    Ok(cli)
}

/// 解析 UBT 路径：命令行 > 环境变量 > 默认值。
fn resolve_ubt(cli_ubt: Option<&str>) -> String {
    cli_ubt
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| std::env::var(ENV_UBT).ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| DEFAULT_UBT.to_string())
}

fn generate_clang(cli: &Cli) -> Result<(), String> {
    // 1. 定位 .uproject
    let uproject: PathBuf = find_uproject(&cli.path)
        .map_err(|e| format!("failed to inspect path '{}': {}", cli.path, e))?
        .ok_or_else(|| format!("{}: {}", NO_UPROJECT_TIP, cli.path))?;
    log(format!("Found uproject: {}", uproject.display()));

    // 2. 解析并校验 UBT
    let ubt = resolve_ubt(cli.ubt.as_deref());
    debug(format!("Resolving UBT: {}", ubt));
    if !ubt::valid_ubt_path(&ubt) {
        return Err(format!("{} (tried '{}')", NO_UBT_TIP, ubt));
    }
    log(format!("UnrealBuildTool OK: {}", ubt));

    // 3. 调用 UBT 生成编译数据库
    let compiler = ubt::resolve_compiler(cli.compiler.as_deref());
    log(format!(
        "Generating clang database (compiler={}{})...",
        compiler,
        cli.compiler_version
            .as_deref()
            .filter(|v| !v.is_empty())
            .map(|v| format!(", version={}", v))
            .unwrap_or_default()
    ));
    let db_path =
        ubt::generate_clang_database(&uproject, &ubt, &compiler, cli.compiler_version.as_deref())?;
    log(format!("Generated: {}", db_path.display()));

    // 4. 隔离处理（项目根目录 = .uproject 所在目录）
    let project_root: &Path = uproject
        .parent()
        .ok_or_else(|| "cannot resolve project root".to_string())?;
    log("Isolating clang intermediate products...");
    let mut processor =
        Processor::new(project_root).map_err(|e| format!("failed to init processor: {}", e))?;

    let mut last_pct = -1i64;
    let result = processor.run(Some(&mut |p: f64| {
        let pct = (p * 100.0).floor() as i64;
        if pct != last_pct {
            last_pct = pct;
            debug(format!("progress: {}%", pct));
        }
    }));

    if !result.success {
        return Err(format!(
            "Failed to process clang database: {}",
            result.error.unwrap_or_else(|| "unknown error".to_string())
        ));
    }

    let isolated_dir = project_root.join("Build").join(constant::ISOLATED_DIRNAME);
    log(format!(
        "Done. {} commands processed.",
        result.command_count
    ));
    log(format!(
        "Isolated artifacts: {}",
        to_unix_separators(&isolated_dir)
    ));
    log(format!(
        "Compilation database: {}",
        to_unix_separators(
            &project_root
                .join(OUTPUT_DIRNAME)
                .join(constant::COMPILE_COMMANDS_FILENAME)
        )
    ));
    Ok(())
}

fn generate_debug(cli: &Cli) -> Result<(), String> {
    // 1. 定位 .uproject
    let uproject: PathBuf = find_uproject(&cli.path)
        .map_err(|e| format!("failed to inspect path '{}': {}", cli.path, e))?
        .ok_or_else(|| format!("{}: {}", NO_UPROJECT_TIP, cli.path))?;
    log(format!("Found uproject: {}", uproject.display()));

    // 2. 解析并校验 UBT
    let ubt = resolve_ubt(cli.ubt.as_deref());
    debug(format!("Resolving UBT: {}", ubt));
    if !ubt::valid_ubt_path(&ubt) {
        return Err(format!("{} (tried '{}')", NO_UBT_TIP, ubt));
    }
    log(format!("UnrealBuildTool OK: {}", ubt));

    // 3. 调用 UBT -vscode 生成 .code-workspace
    log("Generating VS Code debug configuration (UBT -vscode)...");
    let workspace = ubt::generate_vscode_config(&uproject, &ubt)?;
    log(format!("Generated: {}", to_unix_separators(&workspace)));

    // 4. 转换为 Zed 配置并移除引擎文件夹
    let project_root: &Path = uproject
        .parent()
        .ok_or_else(|| "cannot resolve project root".to_string())?;
    log("Converting VS Code configuration to Zed configuration...");
    let result = debug::convert_workspace(&workspace, project_root)?;
    log(format!(
        "Done. {} tasks, {} launches, {} engine folder(s) removed.",
        result.task_count, result.launch_count, result.removed_folder_count
    ));
    log(format!(
        "Zed config: {}",
        to_unix_separators(&project_root.join(constant::ZED_DIRNAME))
    ));
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = match parse_args(&args) {
        Ok(c) => c,
        Err(msg) => {
            if !msg.is_empty() {
                error(&msg);
            }
            println!("{}", USAGE);
            return if msg.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
    };

    set_verbose(cli.verbose);

    let result = match cli.command.as_str() {
        "-generate_clang" => generate_clang(&cli),
        "-generate_debug" => generate_debug(&cli),
        _ => Err(format!("unsupported command: {}", cli.command)),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            error(&e);
            ExitCode::FAILURE
        }
    }
}
