use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sqlx::{sqlite::SqlitePoolOptions, FromRow, SqlitePool};
use tauri::{Manager, State};
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    pool: SqlitePool,
    data_dir: PathBuf,
}

#[derive(Debug, Serialize, FromRow)]
struct Todo {
    id: String,
    title: String,
    completed: i64,
    position: i64,
    remind_at: Option<String>,
    reminder_ref: Option<String>,
    created_at: String,
    updated_at: String,
    /// 是否已触发过系统提醒（由提醒脚本写的标记文件推断，数据库不存此列）。
    #[sqlx(default)]
    reminded: bool,
}

#[derive(Debug, Serialize, FromRow)]
struct Memo {
    id: String,
    title: String,
    body: String,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Deserialize)]
struct TodoInput {
    id: Option<String>,
    title: String,
}

#[derive(Debug, Deserialize)]
struct MemoInput {
    id: Option<String>,
    title: String,
    body: String,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
struct SyncTodo {
    id: String,
    title: String,
    completed: i64,
    position: i64,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
struct SyncMemo {
    id: String,
    title: String,
    body: String,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct SyncData {
    todos: Vec<SyncTodo>,
    memos: Vec<SyncMemo>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Tombstone {
    id: String,
    deleted_at: String,
}

async fn init_pool(path: &Path) -> Result<SqlitePool, sqlx::Error> {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true),
        )
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

fn clean(value: &str) -> String { value.trim().to_string() }

/// 扫描提醒目录下的 `.reminded` 标记文件，返回已经触发过提醒的待办 id 集合。
/// 标记文件由系统提醒脚本（Windows 计划任务）到点时写入，App 不运行也能记录。
fn collect_reminded_ids(dir: &Path) -> HashSet<String> {
    let mut ids = HashSet::new();
    if let Ok(entries) = fs::read_dir(dir.join("reminders")) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                if let Some(id) = name.strip_suffix(".reminded") {
                    ids.insert(id.to_string());
                }
            }
        }
    }
    ids
}

/// 每条待办在系统提醒里都带一个标记，便于后续按待办取消或清理残留提醒。
const REMINDER_MARKER: &str = "#red-horizon-todo:";

fn reminder_marker(todo_id: &str) -> String { format!("{REMINDER_MARKER}{todo_id}") }

/// 把 `YYYY-MM-DDTHH:MM` 拆成 (年, 月, 日, 时, 分)。
fn split_remind_at(value: &str) -> Result<(i32, u32, u32, u32, u32), String> {
    let (date, time) = value.split_once('T').ok_or_else(|| "提醒时间格式不正确".to_string())?;
    let mut date_parts = date.split('-');
    let mut time_parts = time.split(':');
    let year = date_parts.next().and_then(|v| v.parse::<i32>().ok());
    let month = date_parts.next().and_then(|v| v.parse::<u32>().ok());
    let day = date_parts.next().and_then(|v| v.parse::<u32>().ok());
    let hour = time_parts.next().and_then(|v| v.parse::<u32>().ok());
    let minute = time_parts.next().and_then(|v| v.parse::<u32>().ok());
    match (year, month, day, hour, minute) {
        (Some(year), Some(month), Some(day), Some(hour), Some(minute)) => Ok((year, month, day, hour, minute)),
        _ => Err("提醒时间格式不正确".to_string()),
    }
}

#[cfg(target_os = "macos")]
mod system_reminder {
    use std::path::Path;
    use std::process::Command;

    use super::split_remind_at;

    /// 通过 JXA 操作「提醒事项」：add 新建一条带到期提醒的待办，delete 按引用或标记删除。
    const SCRIPT: &str = r##"
function run(argv) {
  var app = Application('Reminders');
  var listName = '小小清单';

  function pickList() {
    try {
      var list = app.lists.byName(listName);
      if (!list.exists()) {
        app.lists.push(app.List({ name: listName }));
        list = app.lists.byName(listName);
      }
      return list;
    } catch (err) {
      return app.lists[0];
    }
  }

  function findByMarker(marker) {
    var all = app.reminders();
    var hits = [];
    for (var i = 0; i < all.length; i++) {
      var body = '';
      try { body = all[i].body() || ''; } catch (err) {}
      if (body.indexOf(marker) >= 0) hits.push(all[i]);
    }
    return hits;
  }

  if (argv[0] === 'add') {
    var marker = argv[2];
    var due = new Date(+argv[3], +argv[4] - 1, +argv[5], +argv[6], +argv[7], 0);
    findByMarker(marker).forEach(function (item) { app.delete(item); });
    pickList().reminders.push(app.Reminder({
      name: argv[1],
      body: marker,
      dueDate: due,
      remindMeDate: due
    }));
    var created = findByMarker(marker);
    return created.length ? created[0].id() : '';
  }

  var reference = argv[1] || '';
  var target = argv[2] || '';
  var removed = 0;
  var all = app.reminders();
  for (var i = all.length - 1; i >= 0; i--) {
    var item = all[i];
    var matched = false;
    if (reference && item.id() === reference) matched = true;
    if (!matched && target) {
      var body = '';
      try { body = item.body() || ''; } catch (err) {}
      if (body.indexOf(target) >= 0) matched = true;
    }
    if (matched) { app.delete(item); removed++; }
  }
  return 'removed:' + removed;
}
"##;

    fn osascript(args: &[String]) -> Result<String, String> {
        let output = Command::new("osascript")
            .arg("-l").arg("JavaScript")
            .arg("-e").arg(SCRIPT)
            .args(args)
            .output()
            .map_err(|e| format!("无法调用系统脚本：{e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stderr = stderr.trim();
            if stderr.contains("-1743") || stderr.contains("Not authorized") {
                return Err("没有权限写入「提醒事项」，请在 系统设置 → 隐私与安全性 → 自动化 中允许「小小清单」控制「提醒事项」".into());
            }
            return Err(format!("写入系统提醒事项失败：{stderr}"));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    pub fn create(_dir: &Path, marker: &str, title: &str, remind_at: &str) -> Result<String, String> {
        let (year, month, day, hour, minute) = split_remind_at(remind_at)?;
        osascript(&[
            "add".into(),
            title.to_string(),
            marker.to_string(),
            year.to_string(),
            month.to_string(),
            day.to_string(),
            hour.to_string(),
            minute.to_string(),
        ])
        .map_err(|err| err.trim().to_string())
    }

    pub fn delete(_dir: &Path, reference: &str, marker: &str) -> Result<(), String> {
        osascript(&["delete".into(), reference.to_string(), marker.to_string()]).map(|_| ())
    }
}

#[cfg(target_os = "windows")]
mod system_reminder {
    use std::fs;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;

    use super::split_remind_at;

    /// Windows 创建控制台子进程默认会分配并闪现一个控制台窗口（蓝色命令框）。
    /// 加上 CREATE_NO_WINDOW 让 powershell 子进程完全后台运行，不弹任何窗口。
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn ps_text(value: &str) -> String { value.replace('\'', "''") }

    fn run_powershell(script: &str) -> Result<String, String> {
        let output = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("无法调用 PowerShell：{e}"))?;
        if !output.status.success() {
            return Err(format!("创建系统提醒任务失败：{}", String::from_utf8_lossy(&output.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// 到点弹一个置顶消息框（不点 OK 不关闭）+ 提示音，并写入「已提醒」标记文件。
    /// 不依赖 App 是否运行：Windows 计划任务独立触发此脚本。
    fn reminder_script(title: &str, marker_file: &str) -> String {
        format!(
            r#"$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
$title = '小小清单'
$body = '待办提醒：{body}'
# 写入已提醒标记，App 下次读取列表时会显示「已提醒」
New-Item -ItemType File -Path '{marker_file}' -Force | Out-Null
# 播放系统提示音
try {{ [System.Media.SystemSounds]::Exclamation.Play() }} catch {{}}
# ServiceNotification 让消息框显示在最前，不点 OK 不关闭
[System.Windows.Forms.MessageBox]::Show($body, $title, [System.Windows.Forms.MessageBoxButtons]::OK, [System.Windows.Forms.MessageBoxIcon]::Information, [System.Windows.Forms.MessageBoxDefaultButton]::Button1, [System.Windows.Forms.MessageBoxOptions]::ServiceNotification)
"#,
            body = ps_text(title),
            marker_file = ps_text(marker_file),
        )
    }

    fn marker_path(dir: &Path, marker: &str) -> std::path::PathBuf {
        let id = marker.rsplit(':').next().unwrap_or("todo");
        dir.join("reminders").join(format!("{id}.reminded"))
    }

    fn task_name(marker: &str) -> String {
        let id = marker.rsplit(':').next().unwrap_or("todo");
        format!("red-horizon-todo-{id}")
    }

    fn script_path(dir: &Path, task: &str) -> std::path::PathBuf {
        dir.join("reminders").join(format!("{task}.ps1"))
    }

    pub fn create(dir: &Path, marker: &str, title: &str, remind_at: &str) -> Result<String, String> {
        let (year, month, day, hour, minute) = split_remind_at(remind_at)?;
        let task = task_name(marker);
        let path = script_path(dir, &task);
        let marker_file = marker_path(dir, marker);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建提醒目录失败：{e}"))?;
        }
        // 重新设置提醒 = 重置为「未提醒」，清掉旧标记文件。
        let _ = fs::remove_file(&marker_file);
        // PowerShell 5.1 读取无 BOM 的 UTF-8 会乱码，这里显式写入 BOM。
        let mut content = String::from("\u{feff}");
        content.push_str(&reminder_script(title, &marker_file.display().to_string()));
        fs::write(&path, content).map_err(|e| format!("写入提醒脚本失败：{e}"))?;

        let script = format!(
            "$ErrorActionPreference = 'Stop'; \
             $action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument '-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{file}\"'; \
             $trigger = New-ScheduledTaskTrigger -Once -At ([datetime]::ParseExact('{stamp}', 'yyyy-MM-dd HH:mm', $null)); \
             $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable; \
             Register-ScheduledTask -TaskName '{task}' -Action $action -Trigger $trigger -Settings $settings -Force | Out-Null",
            file = path.display(),
            stamp = format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}"),
            task = ps_text(&task),
        );
        run_powershell(&script)?;
        Ok(task)
    }

    pub fn delete(dir: &Path, reference: &str, marker: &str) -> Result<(), String> {
        let task = if reference.is_empty() { task_name(marker) } else { reference.to_string() };
        let _ = run_powershell(&format!(
            "Unregister-ScheduledTask -TaskName '{}' -Confirm:$false -ErrorAction SilentlyContinue",
            ps_text(&task)
        ));
        let _ = fs::remove_file(script_path(dir, &task));
        let _ = fs::remove_file(marker_path(dir, marker));
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod system_reminder {
    use std::path::Path;

    pub fn create(_dir: &Path, _marker: &str, _title: &str, _remind_at: &str) -> Result<String, String> {
        Err("当前系统暂不支持添加到系统提醒".into())
    }

    pub fn delete(_dir: &Path, _reference: &str, _marker: &str) -> Result<(), String> { Ok(()) }
}


#[tauri::command]
async fn list_todos(state: State<'_, AppState>) -> Result<Vec<Todo>, String> {
    let mut todos = sqlx::query_as::<_, Todo>("SELECT * FROM todos ORDER BY completed ASC, position ASC, updated_at DESC")
        .fetch_all(&state.pool).await.map_err(|e| e.to_string())?;
    let reminded_ids = collect_reminded_ids(&state.data_dir);
    for todo in todos.iter_mut() {
        todo.reminded = todo.remind_at.is_some() && reminded_ids.contains(&todo.id);
    }
    Ok(todos)
}

#[tauri::command]
async fn save_todo(state: State<'_, AppState>, input: TodoInput) -> Result<Todo, String> {
    let title = clean(&input.title);
    if title.is_empty() { return Err("待办事项不能为空".into()); }
    let id = input.id.unwrap_or_else(|| Uuid::new_v4().to_string());
    sqlx::query("INSERT INTO todos (id, title, position) VALUES (?1, ?2, (SELECT COALESCE(MIN(position), 0) - 1 FROM todos)) ON CONFLICT(id) DO UPDATE SET title = excluded.title, updated_at = datetime('now')")
        .bind(&id).bind(&title).execute(&state.pool).await.map_err(|e| e.to_string())?;
    sqlx::query_as::<_, Todo>("SELECT * FROM todos WHERE id = ?1").bind(id).fetch_one(&state.pool).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn move_todo(state: State<'_, AppState>, id: String, direction: i64) -> Result<(), String> {
    if direction != -1 && direction != 1 { return Err("无效的移动方向".into()); }
    let mut tx = state.pool.begin().await.map_err(|e| e.to_string())?;
    let current = sqlx::query_as::<_, (i64, i64)>("SELECT position, completed FROM todos WHERE id = ?1")
        .bind(&id).fetch_optional(&mut *tx).await.map_err(|e| e.to_string())?
        .ok_or_else(|| "待办事项不存在".to_string())?;
    let neighbor = if direction < 0 {
        sqlx::query_as::<_, (String, i64)>("SELECT id, position FROM todos WHERE completed = ?1 AND position < ?2 ORDER BY position DESC LIMIT 1")
            .bind(current.1).bind(current.0).fetch_optional(&mut *tx).await.map_err(|e| e.to_string())?
    } else {
        sqlx::query_as::<_, (String, i64)>("SELECT id, position FROM todos WHERE completed = ?1 AND position > ?2 ORDER BY position ASC LIMIT 1")
            .bind(current.1).bind(current.0).fetch_optional(&mut *tx).await.map_err(|e| e.to_string())?
    };
    if let Some((neighbor_id, neighbor_position)) = neighbor {
        sqlx::query("UPDATE todos SET position = ?1 WHERE id = ?2").bind(neighbor_position).bind(&id).execute(&mut *tx).await.map_err(|e| e.to_string())?;
        sqlx::query("UPDATE todos SET position = ?1 WHERE id = ?2").bind(current.0).bind(neighbor_id).execute(&mut *tx).await.map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_todo_completed(state: State<'_, AppState>, id: String, completed: bool) -> Result<(), String> {
    if completed {
        clear_reminder(&state, &id).await?;
    }
    sqlx::query("UPDATE todos SET completed = ?1, updated_at = datetime('now') WHERE id = ?2")
        .bind(completed as i64).bind(id).execute(&state.pool).await.map_err(|e| e.to_string()).map(|_| ())
}

#[tauri::command]
async fn set_todo_reminder(state: State<'_, AppState>, id: String, remind_at: Option<String>) -> Result<Todo, String> {
    let todo = sqlx::query_as::<_, Todo>("SELECT * FROM todos WHERE id = ?1")
        .bind(&id).fetch_optional(&state.pool).await.map_err(|e| e.to_string())?
        .ok_or_else(|| "待办事项不存在".to_string())?;

    let marker = reminder_marker(&id);
    let _ = system_reminder::delete(&state.data_dir, todo.reminder_ref.as_deref().unwrap_or(""), &marker);

    let (remind_at, reminder_ref) = match remind_at {
        Some(value) => {
            if value.trim().is_empty() { (None, None) }
            else {
                match system_reminder::create(&state.data_dir, &marker, &todo.title, &value) {
                    Ok(reference) => (Some(value), Some(reference)),
                    Err(err) => {
                        // 旧的系统提醒已经删掉，这里同步清空数据库，避免界面显示一条不存在的提醒。
                        sqlx::query("UPDATE todos SET remind_at = NULL, reminder_ref = NULL WHERE id = ?1")
                            .bind(&id).execute(&state.pool).await.map_err(|e| e.to_string())?;
                        return Err(err);
                    }
                }
            }
        }
        None => (None, None),
    };

    sqlx::query("UPDATE todos SET remind_at = ?1, reminder_ref = ?2, updated_at = datetime('now') WHERE id = ?3")
        .bind(&remind_at).bind(&reminder_ref).bind(&id)
        .execute(&state.pool).await.map_err(|e| e.to_string())?;

    sqlx::query_as::<_, Todo>("SELECT * FROM todos WHERE id = ?1")
        .bind(id).fetch_one(&state.pool).await.map_err(|e| e.to_string())
}

/// 取消某条待办在系统里已经注册的提醒，并清空数据库里的提醒字段。
async fn clear_reminder(state: &AppState, id: &str) -> Result<(), String> {
    let existing = sqlx::query_as::<_, (Option<String>, Option<String>)>(
        "SELECT remind_at, reminder_ref FROM todos WHERE id = ?1",
    )
    .bind(id).fetch_optional(&state.pool).await.map_err(|e| e.to_string())?;
    let Some((remind_at, reminder_ref)) = existing else { return Ok(()) };
    if remind_at.is_none() && reminder_ref.is_none() { return Ok(()); }

    let _ = system_reminder::delete(&state.data_dir, reminder_ref.as_deref().unwrap_or(""), &reminder_marker(id));
    sqlx::query("UPDATE todos SET remind_at = NULL, reminder_ref = NULL WHERE id = ?1")
        .bind(id).execute(&state.pool).await.map_err(|e| e.to_string()).map(|_| ())
}

#[tauri::command]
async fn delete_todo(state: State<'_, AppState>, id: String) -> Result<(), String> {
    clear_reminder(&state, &id).await?;
    sqlx::query("DELETE FROM todos WHERE id = ?1").bind(id).execute(&state.pool).await.map_err(|e| e.to_string()).map(|_| ())
}

#[tauri::command]
async fn list_memos(state: State<'_, AppState>) -> Result<Vec<Memo>, String> {
    sqlx::query_as::<_, Memo>("SELECT * FROM memos ORDER BY updated_at DESC")
        .fetch_all(&state.pool).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_memo(state: State<'_, AppState>, input: MemoInput) -> Result<Memo, String> {
    let title = clean(&input.title);
    let body = input.body.trim().to_string();
    if title.is_empty() && body.is_empty() { return Err("备忘录内容不能为空".into()); }
    let title = if title.is_empty() { "未命名备忘录".into() } else { title };
    let id = input.id.unwrap_or_else(|| Uuid::new_v4().to_string());
    sqlx::query("INSERT INTO memos (id, title, body) VALUES (?1, ?2, ?3) ON CONFLICT(id) DO UPDATE SET title = excluded.title, body = excluded.body, updated_at = datetime('now')")
        .bind(&id).bind(&title).bind(&body).execute(&state.pool).await.map_err(|e| e.to_string())?;
    sqlx::query_as::<_, Memo>("SELECT * FROM memos WHERE id = ?1").bind(id).fetch_one(&state.pool).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_memo(state: State<'_, AppState>, id: String) -> Result<(), String> {
    sqlx::query("DELETE FROM memos WHERE id = ?1").bind(id).execute(&state.pool).await.map_err(|e| e.to_string()).map(|_| ())
}

fn tombstone_map(list: &[Tombstone]) -> HashMap<String, String> {
    let mut map: HashMap<String, String> = HashMap::new();
    for item in list {
        let id = item.id.trim();
        let deleted_at = item.deleted_at.trim();
        if id.is_empty() || deleted_at.is_empty() { continue; }
        match map.get(id) {
            Some(prev) if prev.as_str() >= deleted_at => {}
            _ => { map.insert(id.to_string(), deleted_at.to_string()); }
        }
    }
    map
}

async fn export_sync_data(pool: &SqlitePool) -> Result<SyncData, String> {
    let todos = sqlx::query_as::<_, SyncTodo>(
        "SELECT id, title, completed, position, created_at, updated_at FROM todos",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let memos = sqlx::query_as::<_, SyncMemo>(
        "SELECT id, title, body, created_at, updated_at FROM memos",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(SyncData { todos, memos })
}

#[tauri::command]
async fn sync_export(state: State<'_, AppState>) -> Result<SyncData, String> {
    export_sync_data(&state.pool).await
}

/// 把云端快照合并到本地：按 updated_at 取较新版本，并应用删除墓碑，最后返回合并后的完整本地数据。
/// 提醒字段（remind_at / reminder_ref）属于本机系统提醒，不参与同步。
#[tauri::command]
async fn sync_merge(
    state: State<'_, AppState>,
    remote: SyncData,
    deleted_todos: Vec<Tombstone>,
    deleted_memos: Vec<Tombstone>,
) -> Result<SyncData, String> {
    let pool = state.pool.clone();
    let todo_tombs = tombstone_map(&deleted_todos);
    let memo_tombs = tombstone_map(&deleted_memos);

    for todo in remote.todos {
        let id = todo.id.trim().to_string();
        let title = todo.title.trim().to_string();
        let updated_at = if todo.updated_at.trim().is_empty() {
            todo.created_at.trim().to_string()
        } else {
            todo.updated_at.trim().to_string()
        };
        if id.is_empty() || title.is_empty() || updated_at.is_empty() { continue; }
        if let Some(deleted_at) = todo_tombs.get(&id) {
            if deleted_at.as_str() >= updated_at.as_str() { continue; }
        }
        let local = sqlx::query_as::<_, (String, i64)>("SELECT updated_at, completed FROM todos WHERE id = ?1")
            .bind(&id).fetch_optional(&pool).await.map_err(|e| e.to_string())?;
        let completed = if todo.completed != 0 { 1i64 } else { 0i64 };
        match local {
            None => {
                let created_at = if todo.created_at.trim().is_empty() {
                    updated_at.clone()
                } else {
                    todo.created_at.trim().to_string()
                };
                sqlx::query("INSERT INTO todos (id, title, completed, position, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
                    .bind(&id).bind(&title).bind(completed).bind(todo.position).bind(&created_at).bind(&updated_at)
                    .execute(&pool).await.map_err(|e| e.to_string())?;
            }
            Some((local_updated, local_completed)) => {
                if updated_at.as_str() > local_updated.as_str() {
                    sqlx::query("UPDATE todos SET title = ?1, completed = ?2, position = ?3, updated_at = ?4 WHERE id = ?5")
                        .bind(&title).bind(completed).bind(todo.position).bind(&updated_at).bind(&id)
                        .execute(&pool).await.map_err(|e| e.to_string())?;
                    if completed != 0 && local_completed == 0 {
                        clear_reminder(&state, &id).await?;
                    }
                }
            }
        }
    }

    for memo in remote.memos {
        let id = memo.id.trim().to_string();
        let updated_at = if memo.updated_at.trim().is_empty() {
            memo.created_at.trim().to_string()
        } else {
            memo.updated_at.trim().to_string()
        };
        if id.is_empty() || updated_at.is_empty() { continue; }
        if let Some(deleted_at) = memo_tombs.get(&id) {
            if deleted_at.as_str() >= updated_at.as_str() { continue; }
        }
        let local = sqlx::query_as::<_, (String,)>("SELECT updated_at FROM memos WHERE id = ?1")
            .bind(&id).fetch_optional(&pool).await.map_err(|e| e.to_string())?;
        let raw_title = memo.title.trim().to_string();
        let title = if raw_title.is_empty() { "未命名备忘录".to_string() } else { raw_title };
        let body = memo.body.trim().to_string();
        match local {
            None => {
                let created_at = if memo.created_at.trim().is_empty() {
                    updated_at.clone()
                } else {
                    memo.created_at.trim().to_string()
                };
                sqlx::query("INSERT INTO memos (id, title, body, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)")
                    .bind(&id).bind(&title).bind(&body).bind(&created_at).bind(&updated_at)
                    .execute(&pool).await.map_err(|e| e.to_string())?;
            }
            Some((local_updated,)) => {
                if updated_at.as_str() > local_updated.as_str() {
                    sqlx::query("UPDATE memos SET title = ?1, body = ?2, updated_at = ?3 WHERE id = ?4")
                        .bind(&title).bind(&body).bind(&updated_at).bind(&id)
                        .execute(&pool).await.map_err(|e| e.to_string())?;
                }
            }
        }
    }

    for (id, deleted_at) in &todo_tombs {
        let local = sqlx::query_as::<_, (String,)>("SELECT updated_at FROM todos WHERE id = ?1")
            .bind(id).fetch_optional(&pool).await.map_err(|e| e.to_string())?;
        if let Some((local_updated,)) = local {
            if local_updated.as_str() <= deleted_at.as_str() {
                clear_reminder(&state, id).await?;
                sqlx::query("DELETE FROM todos WHERE id = ?1").bind(id).execute(&pool).await.map_err(|e| e.to_string())?;
            }
        }
    }
    for (id, deleted_at) in &memo_tombs {
        let local = sqlx::query_as::<_, (String,)>("SELECT updated_at FROM memos WHERE id = ?1")
            .bind(id).fetch_optional(&pool).await.map_err(|e| e.to_string())?;
        if let Some((local_updated,)) = local {
            if local_updated.as_str() <= deleted_at.as_str() {
                sqlx::query("DELETE FROM memos WHERE id = ?1").bind(id).execute(&pool).await.map_err(|e| e.to_string())?;
            }
        }
    }

    export_sync_data(&pool).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            fs::create_dir_all(&dir)?;
            let pool = tauri::async_runtime::block_on(init_pool(&dir.join("red-horizon.db")))?;
            app.manage(AppState { pool, data_dir: dir });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_todos, save_todo, set_todo_completed, delete_todo, move_todo, set_todo_reminder,
            list_memos, save_memo, delete_memo, sync_export, sync_merge
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
