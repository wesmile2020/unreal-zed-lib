use std::fs;
use std::path::Path;

use serde::Serialize;
use serde_json::{Serializer, Value, ser::PrettyFormatter};

use crate::constant::{
    ENGINE_FOLDER_NAME, ZED_DEBUG_FILENAME, ZED_DIRNAME, ZED_TASKS_FILENAME,
};
use crate::logger::debug;

/// 转换结果统计。
#[derive(Debug, PartialEq)]
pub struct ConvertResult {
    pub task_count: usize,
    pub launch_count: usize,
    pub removed_folder_count: usize,
}

/// process.js 中 zedTasks 的字段结构（字段顺序与 JS 对象一致）。
#[derive(Debug, Serialize)]
struct ZedTask {
    label: Value,
    command: Value,
    args: Value,
    cwd: Value,
    use_new_terminal: bool,
}

/// process.js 中 zedLaunchs 的字段结构。
#[derive(Debug, Serialize)]
struct ZedLaunch {
    label: Value,
    adapter: &'static str,
    request: &'static str,
    program: Value,
    cwd: Value,
    args: Value,
    build: Value,
}

fn value_or_null(v: Option<&Value>) -> Value {
    v.cloned().unwrap_or(Value::Null)
}

/// 把 workspace.tasks.tasks 转换为 Zed tasks 数组。
fn convert_tasks(workspace: &Value) -> Result<Vec<ZedTask>, String> {
    let tasks = workspace
        .get("tasks")
        .and_then(|t| t.get("tasks"))
        .and_then(Value::as_array)
        .ok_or("workspace.tasks.tasks is missing or not an array")?;

    Ok(tasks
        .iter()
        .map(|item| ZedTask {
            label: value_or_null(item.get("label")),
            command: value_or_null(item.get("command")),
            args: value_or_null(item.get("args")),
            cwd: value_or_null(item.get("options").and_then(|o| o.get("cwd"))),
            use_new_terminal: false,
        })
        .collect())
}

/// 把 workspace.launch.configurations 转换为 Zed debug 数组。
fn convert_launches(workspace: &Value) -> Result<Vec<ZedLaunch>, String> {
    let launches = workspace
        .get("launch")
        .and_then(|l| l.get("configurations"))
        .and_then(Value::as_array)
        .ok_or("workspace.launch.configurations is missing or not an array")?;

    Ok(launches
        .iter()
        .map(|item| ZedLaunch {
            label: value_or_null(item.get("name")),
            adapter: "CodeLLDB",
            request: "launch",
            program: value_or_null(item.get("program")),
            cwd: value_or_null(item.get("cwd")),
            args: value_or_null(item.get("args")),
            build: value_or_null(item.get("preLaunchTask")),
        })
        .collect())
}

/// 判断一个 folders 项是否为需要移除的引擎文件夹。
///
/// 匹配规则：name 为 UE5（大小写不敏感），或 path 的末段以 `UE_` 开头
/// （兼容不同引擎版本，例如 UE_5.7）。
fn is_engine_folder(folder: &Value) -> bool {
    let name = folder.get("name").and_then(Value::as_str).unwrap_or("");
    if name.eq_ignore_ascii_case(ENGINE_FOLDER_NAME) {
        return true;
    }

    let path = folder.get("path").and_then(Value::as_str).unwrap_or("");
    let last = path.rsplit(['\\', '/']).next().unwrap_or("");
    last.len() >= 3 && last[..3].eq_ignore_ascii_case("UE_")
}

/// 从 workspace.folders 中移除引擎文件夹，返回移除数量。
fn remove_engine_folders(workspace: &mut Value) -> usize {
    let Some(folders) = workspace.get_mut("folders").and_then(Value::as_array_mut) else {
        return 0;
    };
    let before = folders.len();
    folders.retain(|folder| !is_engine_folder(folder));
    before - folders.len()
}

/// 以 4 空格缩进序列化（与 process.js 的 JSON.stringify(_, null, 4) 一致）。
fn to_pretty_json<T: Serialize>(value: &T) -> Result<String, String> {
    let mut buf = Vec::new();
    let formatter = PrettyFormatter::with_indent(b"    ");
    let mut ser = Serializer::with_formatter(&mut buf, formatter);
    value.serialize(&mut ser).map_err(|e| e.to_string())?;
    String::from_utf8(buf).map_err(|e| e.to_string())
}

/// 读取 UBT 生成的 VS Code workspace，转换为 Zed 配置并剔除引擎文件夹。
///
/// - `workspace_path`：`<Project>.code-workspace` 路径
/// - `project_root`：项目根目录，`.zed/` 将写在此处
pub fn convert_workspace(
    workspace_path: &Path,
    project_root: &Path,
) -> Result<ConvertResult, String> {
    let text = fs::read_to_string(workspace_path)
        .map_err(|e| format!("failed to read {}: {}", workspace_path.display(), e))?;
    let mut workspace: Value = serde_json::from_str(&text)
        .map_err(|e| format!("failed to parse {}: {}", workspace_path.display(), e))?;

    // 1. tasks -> .zed/tasks.json
    let tasks = convert_tasks(&workspace)?;
    // 2. launch -> .zed/debug.json
    let launches = convert_launches(&workspace)?;

    let zed_dir = project_root.join(ZED_DIRNAME);
    fs::create_dir_all(&zed_dir)
        .map_err(|e| format!("failed to create {}: {}", zed_dir.display(), e))?;

    let tasks_path = zed_dir.join(ZED_TASKS_FILENAME);
    fs::write(&tasks_path, to_pretty_json(&tasks)?)
        .map_err(|e| format!("failed to write {}: {}", tasks_path.display(), e))?;
    debug(&format!("wrote {} tasks to {}", tasks.len(), tasks_path.display()));

    let debug_path = zed_dir.join(ZED_DEBUG_FILENAME);
    fs::write(&debug_path, to_pretty_json(&launches)?)
        .map_err(|e| format!("failed to write {}: {}", debug_path.display(), e))?;
    debug(&format!(
        "wrote {} launches to {}",
        launches.len(),
        debug_path.display()
    ));

    // 3. 删除 folders 中的引擎项，写回 workspace
    let removed = remove_engine_folders(&mut workspace);
    if removed > 0 {
        fs::write(workspace_path, to_pretty_json(&workspace)?)
            .map_err(|e| format!("failed to write {}: {}", workspace_path.display(), e))?;
        debug(&format!("removed {} engine folder(s) from workspace", removed));
    }

    Ok(ConvertResult {
        task_count: tasks.len(),
        launch_count: launches.len(),
        removed_folder_count: removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_workspace() -> Value {
        json!({
            "folders": [
                { "name": "Render", "path": "." },
                { "name": "UE5", "path": "D:\\UE_5.7" }
            ],
            "settings": { "editor.fontSize": 14 },
            "tasks": {
                "version": "2.0.0",
                "tasks": [
                    {
                        "label": "Render Win64 Debug Build",
                        "command": "Engine\\Build\\BatchFiles\\Build.bat",
                        "args": ["Render", "Win64", "Debug"],
                        "options": { "cwd": "D:\\UE_5.7" }
                    }
                ]
            },
            "launch": {
                "version": "0.2.0",
                "configurations": [
                    {
                        "name": "Launch Render (Debug)",
                        "program": "D:/work/Render/Binaries/UnrealGame.exe",
                        "cwd": "D:\\UE_5.7",
                        "args": [],
                        "preLaunchTask": "Render Win64 Debug Build"
                    }
                ]
            }
        })
    }

    #[test]
    fn tasks_match_process_js_shape() {
        let ws = sample_workspace();
        let tasks = convert_tasks(&ws).unwrap();
        assert_eq!(tasks.len(), 1);
        let value = serde_json::to_value(&tasks[0]).unwrap();
        assert_eq!(
            value,
            json!({
                "label": "Render Win64 Debug Build",
                "command": "Engine\\Build\\BatchFiles\\Build.bat",
                "args": ["Render", "Win64", "Debug"],
                "cwd": "D:\\UE_5.7",
                "use_new_terminal": false
            })
        );
    }

    #[test]
    fn launches_match_process_js_shape() {
        let ws = sample_workspace();
        let launches = convert_launches(&ws).unwrap();
        assert_eq!(launches.len(), 1);
        let value = serde_json::to_value(&launches[0]).unwrap();
        assert_eq!(
            value,
            json!({
                "label": "Launch Render (Debug)",
                "adapter": "CodeLLDB",
                "request": "launch",
                "program": "D:/work/Render/Binaries/UnrealGame.exe",
                "cwd": "D:\\UE_5.7",
                "args": [],
                "build": "Render Win64 Debug Build"
            })
        );
    }

    #[test]
    fn removes_only_engine_folder() {
        let mut ws = sample_workspace();
        assert_eq!(remove_engine_folders(&mut ws), 1);
        let folders = ws.get("folders").unwrap().as_array().unwrap();
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].get("name").unwrap(), "Render");
        // 其他字段应完整保留
        assert!(ws.get("settings").is_some());
        assert!(ws.get("tasks").is_some());
    }

    #[test]
    fn engine_folder_detection() {
        assert!(is_engine_folder(&json!({"name": "UE5", "path": "D:\\UE_5.7"})));
        assert!(is_engine_folder(&json!({"name": "Engine", "path": "C:/Program/UE_5.6"})));
        assert!(!is_engine_folder(&json!({"name": "Render", "path": "."})));
    }

    #[test]
    fn pretty_json_uses_four_space_indent() {
        let s = to_pretty_json(&json!({"a": [1]})).unwrap();
        assert_eq!(s, "{\n    \"a\": [\n        1\n    ]\n}");
    }
}
