<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef, watch } from "vue";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { check } from "@tauri-apps/plugin-updater";

type Todo = { id: string; title: string; completed: number; position: number; remind_at: string | null; reminder_ref: string | null; created_at: string; updated_at: string; reminded: boolean };
type Memo = { id: string; title: string; body: string; created_at: string; updated_at: string };
type View = "todos" | "memos";

const view = ref<View>("todos");
const todos = ref<Todo[]>([]);
const memos = ref<Memo[]>([]);
const todoDraft = ref("");
const editingId = ref<string | null>(null);
const editingText = ref("");
const remindEditingId = ref<string | null>(null);
const remindDraft = ref("");
const remindSaving = ref(false);
const selectedId = ref<string | null>(null);
const memoTitle = ref("");
const memoBody = ref("");
const memoEditor = ref<HTMLElement | null>(null);
const loading = ref(true);
const error = ref("");
const pendingUpdate = shallowRef<Awaited<ReturnType<typeof check>> | null>(null);
const updateVersion = ref("");
const updateBody = ref("");
const updating = ref(false);
const downloading = ref(false);
const downloadProgress = ref(0);
const downloadedBytes = ref(0);
const downloadTotal = ref(0);
const updateReady = ref(false);
const isMac = /Macintosh|Mac OS X/i.test(navigator.userAgent);
const appVersion = ref("");
const releasesUrl = "https://github.com/keerkeerhi/todolist/releases/latest";

const remaining = computed(() => todos.value.filter((todo) => !todo.completed).length);
const selectedMemo = computed(() => memos.value.find((memo) => memo.id === selectedId.value) ?? null);

let saveTimer: number | undefined;

async function load() {
  loading.value = true;
  error.value = "";
  try {
    const [todoList, memoList] = await Promise.all([
      invoke<Todo[]>("list_todos"),
      invoke<Memo[]>("list_memos"),
    ]);
    todos.value = todoList;
    memos.value = memoList;
    if (!selectedId.value && memoList[0]) selectMemo(memoList[0]);
  } catch (err) {
    error.value = String(err);
  } finally {
    loading.value = false;
  }
}

async function loadTodos() {
  try {
    todos.value = await invoke<Todo[]>("list_todos");
  } catch (err) {
    error.value = String(err);
  }
}

async function checkForUpdates() {
  try {
    const update = await check();
    if (update) {
      pendingUpdate.value = update;
      updateVersion.value = update.version;
      updateBody.value = update.body ?? "";
    }
  } catch {
    // 更新检查是可选的，失败不打扰正常使用
  }
}

async function installUpdate() {
  if (isMac || !pendingUpdate.value) return;
  if (updateReady.value) {
    await relaunch();
    return;
  }
  updating.value = true;
  downloading.value = true;
  downloadProgress.value = 0;
  downloadedBytes.value = 0;
  downloadTotal.value = 0;
  try {
    await pendingUpdate.value.downloadAndInstall((event) => {
      if (event.event === "Started") {
        downloadProgress.value = 0;
        downloadTotal.value = event.data.contentLength ?? 0;
      } else if (event.event === "Progress") {
        downloadedBytes.value += event.data.chunkLength;
        if (downloadTotal.value > 0) downloadProgress.value = Math.min(100, Math.round((downloadedBytes.value / downloadTotal.value) * 100));
      } else if (event.event === "Finished") {
        downloadProgress.value = 100;
      }
    });
    downloading.value = false;
    updateReady.value = true;
    // 下载安装完成后自动重启应用完成替换
    await relaunch();
  } catch (err) {
    error.value = `更新失败：${String(err)}`;
    updating.value = false;
    downloading.value = false;
  }
}

async function addTodo() {
  const title = todoDraft.value.trim();
  if (!title) return;
  try {
    await invoke("save_todo", { input: { title } });
    todoDraft.value = "";
    await loadTodos();
  } catch (err) {
    error.value = String(err);
  }
}

async function toggleTodo(todo: Todo) {
  try {
    await invoke("set_todo_completed", { id: todo.id, completed: !todo.completed });
    await loadTodos();
  } catch (err) {
    error.value = String(err);
  }
}

function beginEdit(todo: Todo) {
  editingId.value = todo.id;
  editingText.value = todo.title;
}

async function saveEdit(todo: Todo) {
  if (editingId.value !== todo.id) return;
  const title = editingText.value.trim();
  editingId.value = null;
  if (!title || title === todo.title) return;
  try {
    await invoke("save_todo", { input: { id: todo.id, title } });
    await loadTodos();
  } catch (err) {
    error.value = String(err);
  }
}

async function removeTodo(todo: Todo) {
  try {
    await invoke("delete_todo", { id: todo.id });
    todos.value = todos.value.filter((item) => item.id !== todo.id);
  } catch (err) {
    error.value = String(err);
  }
}

async function moveTodo(todo: Todo, direction: -1 | 1) {
  try {
    await invoke("move_todo", { id: todo.id, direction });
    await loadTodos();
  } catch (err) {
    error.value = String(err);
  }
}

function nextHourValue() {
  const date = new Date();
  date.setSeconds(0, 0);
  date.setMinutes(0);
  date.setHours(date.getHours() + 1);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function beginReminder(todo: Todo) {
  remindEditingId.value = todo.id;
  remindDraft.value = todo.remind_at ?? nextHourValue();
}

function formatRemindAt(value: string) {
  const [date, time] = value.split("T");
  const [, month, day] = date.split("-");
  return `${Number(month)}月${Number(day)}日 ${time}`;
}

async function saveReminder(todo: Todo) {
  const value = remindDraft.value;
  if (!value) return;
  remindSaving.value = true;
  try {
    await invoke<Todo>("set_todo_reminder", { id: todo.id, remindAt: value });
    remindEditingId.value = null;
    await loadTodos();
  } catch (err) {
    error.value = String(err);
  } finally {
    remindSaving.value = false;
  }
}

async function clearReminder(todo: Todo) {
  remindSaving.value = true;
  try {
    await invoke<Todo>("set_todo_reminder", { id: todo.id, remindAt: null });
    remindEditingId.value = null;
    await loadTodos();
  } catch (err) {
    error.value = String(err);
  } finally {
    remindSaving.value = false;
  }
}

function setMemoEditorContent(value: string) {
  if (!memoEditor.value) return;
  if (/<\/?[a-z][\s\S]*>/i.test(value)) memoEditor.value.innerHTML = value;
  else memoEditor.value.textContent = value;
  memoBody.value = memoEditor.value.innerHTML;
}

function upsertMemo(memo: Memo) {
  const index = memos.value.findIndex((item) => item.id === memo.id);
  if (index >= 0) memos.value[index] = memo;
  else memos.value.unshift(memo);
  memos.value.sort((a, b) => b.updated_at.localeCompare(a.updated_at));
}

function newMemo() {
  flushSave();
  view.value = "memos";
  selectedId.value = null;
  memoTitle.value = "";
  memoBody.value = "";
  nextTick(() => {
    setMemoEditorContent("");
    document.querySelector<HTMLInputElement>("#memo-title")?.focus();
  });
}

function selectMemo(memo: Memo) {
  if (selectedId.value === memo.id) return;
  flushSave();
  selectedId.value = memo.id;
  memoTitle.value = memo.title;
  memoBody.value = memo.body;
  nextTick(() => setMemoEditorContent(memo.body));
}

function updateMemoBody() {
  memoBody.value = memoEditor.value?.innerHTML ?? "";
}

function insertHtmlAtCursor(html: string) {
  const selection = window.getSelection();
  if (!selection?.rangeCount) return;
  const range = selection.getRangeAt(0);
  range.deleteContents();
  const fragment = range.createContextualFragment(html);
  range.insertNode(fragment);
  range.collapse(false);
  selection.removeAllRanges();
  selection.addRange(range);
  updateMemoBody();
}

function handleMemoPaste(event: ClipboardEvent) {
  const items = Array.from(event.clipboardData?.items ?? []);
  const imageItems = items.filter((item) => item.type.startsWith("image/"));
  if (!imageItems.length) {
    event.preventDefault();
    document.execCommand("insertText", false, event.clipboardData?.getData("text/plain") ?? "");
    updateMemoBody();
    return;
  }
  event.preventDefault();
  imageItems.forEach((item) => {
    const file = item.getAsFile();
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      insertHtmlAtCursor(`<img src="${reader.result}" alt="粘贴的图片" />`);
      scheduleSave();
    };
    reader.readAsDataURL(file);
  });
}

function memoPreview(body: string) {
  const container = document.createElement("div");
  container.innerHTML = body;
  const text = (container.textContent ?? "").trim();
  return text || (container.querySelector("img") ? "图片" : "暂无内容");
}

function scheduleSave() {
  updateMemoBody();
  if (saveTimer) window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(() => {
    saveTimer = undefined;
    void saveMemo();
  }, 700);
}

function flushSave() {
  if (!saveTimer) return;
  window.clearTimeout(saveTimer);
  saveTimer = undefined;
  void saveMemo();
}

async function saveMemo() {
  updateMemoBody();
  const id = selectedId.value;
  const title = memoTitle.value.trim();
  const body = memoBody.value;
  if (!title && !body.replace(/<[^>]*>/g, "").trim() && !body.includes("<img")) return;
  try {
    const saved = await invoke<Memo>("save_memo", { input: { id: id ?? undefined, title, body } });
    if (selectedId.value === id) selectedId.value = saved.id;
    upsertMemo(saved);
  } catch (err) {
    error.value = String(err);
  }
}

async function removeMemo() {
  if (saveTimer) {
    window.clearTimeout(saveTimer);
    saveTimer = undefined;
  }
  const id = selectedId.value;
  if (!id) {
    memoTitle.value = "";
    memoBody.value = "";
    setMemoEditorContent("");
    return;
  }
  try {
    await invoke("delete_memo", { id });
    memos.value = memos.value.filter((memo) => memo.id !== id);
    selectedId.value = null;
    memoTitle.value = "";
    memoBody.value = "";
    setMemoEditorContent("");
    if (memos.value[0]) selectMemo(memos.value[0]);
  } catch (err) {
    error.value = String(err);
  }
}

async function loadAppVersion() {
  try { appVersion.value = await getVersion(); } catch { appVersion.value = "开发版"; }
}

watch(view, (nextView) => {
  if (nextView !== "memos") return;
  nextTick(() => setMemoEditorContent(selectedMemo.value?.body ?? memoBody.value));
});

// App 运行时定时刷新列表，让「已提醒」状态在提醒触发后能自动显现。
let remindPollTimer: number | undefined;
onMounted(() => {
  load();
  checkForUpdates();
  loadAppVersion();
  remindPollTimer = window.setInterval(() => { void loadTodos(); }, 60000);
});
onUnmounted(() => {
  if (remindPollTimer) window.clearInterval(remindPollTimer);
});
</script>

<template>
  <div class="app">
    <aside class="sidebar">
      <button class="nav-item" :class="{ active: view === 'todos' }" @click="view = 'todos'">
        <span>待办清单</span>
        <span class="count">{{ remaining }}</span>
      </button>
      <button class="nav-item" :class="{ active: view === 'memos' }" @click="view = 'memos'">
        <span>备忘录</span>
        <span class="count">{{ memos.length }}</span>
      </button>
      <div class="sidebar-footer">版本 {{ appVersion || '读取中…' }}</div>
    </aside>

    <main class="content">
      <div v-if="pendingUpdate" class="update-card">
        <div class="update-head">
          <strong>发现新版本 {{ updateVersion }}</strong>
          <span v-if="appVersion" class="update-current">当前 {{ appVersion }}</span>
        </div>
        <div v-if="updateBody" class="update-notes"><pre>{{ updateBody }}</pre></div>
        <div v-if="downloading" class="update-progress">
          <div class="progress-bar"><div class="progress-fill" :style="{ width: downloadProgress + '%' }"></div></div>
          <span>正在下载 {{ downloadProgress }}%</span>
        </div>
        <div class="update-actions">
          <button v-if="!isMac" :disabled="updating && !updateReady" @click="installUpdate">
            {{ updateReady ? '重启完成更新' : (downloading ? '下载中…' : '立即更新') }}
          </button>
          <a v-else :href="releasesUrl" target="_blank" rel="noopener">到 GitHub Releases 下载</a>
          <button class="dismiss" @click="pendingUpdate = null">稍后</button>
        </div>
      </div>
      <div v-if="error" class="error">{{ error }} <button @click="load">重试</button></div>

      <section v-if="view === 'todos'" class="pane">
        <header class="pane-head">
          <h1>待办清单</h1>
          <span>{{ remaining }} 项未完成</span>
        </header>

        <form class="add-row" @submit.prevent="addTodo">
          <span class="plus">+</span>
          <input id="todo-input" v-model="todoDraft" placeholder="新建待办" autocomplete="off" />
        </form>

        <p v-if="loading" class="hint">正在加载…</p>
        <p v-else-if="!todos.length" class="hint">暂无待办。写下第一件事开始。</p>
        <ul v-else class="todo-list">
          <template v-for="todo in todos" :key="todo.id">
            <li class="todo-item" :class="{ done: !!todo.completed }">
              <button class="check" :aria-label="todo.completed ? '标记未完成' : '标记完成'" @click="toggleTodo(todo)">
                {{ todo.completed ? '✓' : '' }}
              </button>
              <input
                v-if="editingId === todo.id"
                v-model="editingText"
                class="edit"
                autofocus
                @keyup.enter="saveEdit(todo)"
                @keyup.esc="editingId = null"
                @blur="saveEdit(todo)"
              />
              <span v-else class="todo-title" @click="beginEdit(todo)">{{ todo.title }}</span>
              <span v-if="todo.remind_at" class="remind-badge" :class="{ reminded: todo.reminded }">
                {{ todo.reminded ? '已提醒 · ' + formatRemindAt(todo.remind_at) : '⏰ ' + formatRemindAt(todo.remind_at) }}
              </span>
              <div class="item-actions">
                <button
                  v-if="!todo.completed"
                  class="remind"
                  :aria-label="todo.remind_at ? '修改提醒' : '添加到系统提醒'"
                  :title="todo.remind_at ? '修改提醒' : '添加到系统提醒'"
                  @click.stop="remindEditingId === todo.id ? (remindEditingId = null) : beginReminder(todo)"
                >⏰</button>
                <button aria-label="上移" title="上移" @click.stop="moveTodo(todo, -1)">↑</button>
                <button aria-label="下移" title="下移" @click.stop="moveTodo(todo, 1)">↓</button>
                <button class="delete" aria-label="删除" title="删除" @click.stop="removeTodo(todo)">×</button>
              </div>
            </li>
            <li v-if="remindEditingId === todo.id" class="remind-editor">
              <input v-model="remindDraft" type="datetime-local" />
              <button :disabled="remindSaving" @click="saveReminder(todo)">保存</button>
              <button @click="remindEditingId = null">取消</button>
              <button v-if="todo.remind_at" class="delete" :disabled="remindSaving" @click="clearReminder(todo)">移除提醒</button>
            </li>
          </template>
        </ul>
      </section>

      <section v-else class="memo-pane">
        <div class="memo-list">
          <button class="new-memo" @click="newMemo">＋ 新备忘录</button>
          <p v-if="!memos.length" class="hint">还没有备忘录</p>
          <button
            v-for="memo in memos"
            :key="memo.id"
            class="memo-item"
            :class="{ selected: selectedId === memo.id }"
            @click="selectMemo(memo)"
          >
            <strong>{{ memo.title }}</strong>
            <span>{{ memoPreview(memo.body) }}</span>
          </button>
        </div>

        <div class="memo-editor">
          <div class="memo-toolbar">
            <button v-if="selectedId" class="delete" @click="removeMemo">删除</button>
          </div>
          <input id="memo-title" v-model="memoTitle" class="memo-title" placeholder="标题" @input="scheduleSave" />
          <div
            ref="memoEditor"
            class="memo-body"
            contenteditable="true"
            role="textbox"
            aria-multiline="true"
            data-placeholder="记录内容，可直接粘贴图片"
            @input="scheduleSave"
            @paste="handleMemoPaste"
          ></div>
        </div>
      </section>
    </main>
  </div>
</template>