/// 编译数据库输出目录名（相对项目根目录）。
pub const OUTPUT_DIRNAME: &str = "build";

/// Clang 中间产物隔离目录名。
pub const ISOLATED_DIRNAME: &str = ".UnrealClang";

/// 编译数据库文件名。
pub const COMPILE_COMMANDS_FILENAME: &str = "compile_commands.json";

/// 默认编译器。
pub const DEFAULT_COMPILER: &str = "Clang";

/// 默认 UnrealBuildTool 命令（依赖 PATH 解析）。
pub const DEFAULT_UBT: &str = "UnrealBuildTool";

/// 可通过环境变量覆盖 UBT 路径。
pub const ENV_UBT: &str = "UNREAL_BUILD_TOOL";

pub const NO_UBT_TIP: &str = "Invalid UnrealBuildTool path, please check --ubt or UNREAL_BUILD_TOOL";
pub const NO_UPROJECT_TIP: &str = "No .uproject file found in the given path";

/// VS Code workspace 文件后缀（UBT -vscode 生成物的后缀）。
pub const VSCODE_WORKSPACE_SUFFIX: &str = ".code-workspace";

/// Zed 配置目录名。
pub const ZED_DIRNAME: &str = ".zed";

/// Zed tasks 配置文件名。
pub const ZED_TASKS_FILENAME: &str = "tasks.json";

/// Zed debug 配置文件名。
pub const ZED_DEBUG_FILENAME: &str = "debug.json";

/// 需要从 workspace.folders 中移除的引擎文件夹名称（大小写不敏感）。
pub const ENGINE_FOLDER_NAME: &str = "UE5";

pub const NO_WORKSPACE_TIP: &str =
    "VS Code workspace file not found after running UnrealBuildTool -vscode";
