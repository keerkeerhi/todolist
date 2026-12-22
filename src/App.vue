<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef, watch } from "vue";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { check } from "@tauri-apps/plugin-updater";
import * as QRCode from "qrcode";
import {
  ApiError,
  createVipOrder,
  createWechatLoginTicket,
  fetchFeedbackList,
  fetchMyInfo,
  fetchVipOrderStatus,
  fetchWechatLoginStatus,
  getToken,
  pullSyncSnapshot,
  pushSyncSnapshot,
  setToken,
  submitFeedback,
  uploadFeedbackImage,
  type FeedbackItem,
  type FeedbackSubmitResult,
  type SyncData,
  type Tombstone,
  type UserInfo,
  type VipInfo,
  type VipOrder,
} from "./api";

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

const USER_KEY = "todo_account_user";
const VIP_KEY = "todo_account_vip";
const TOMBSTONE_KEY = "todo_sync_tombstones";
const LAST_SYNC_KEY = "todo_last_sync_at";

function readJson<T>(key: string): T | null {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : null;
  } catch {
    return null;
  }
}

function formatDate(ms: number) {
  const date = new Date(ms);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}
function formatSyncTime(ms: number) {
  const date = new Date(ms);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}
function utcNowString() {
  return new Date().toISOString().slice(0, 19).replace("T", " ");
}
function errMessage(err: unknown) {
  return err instanceof Error ? err.message : String(err);
}

const currentUser = ref<UserInfo | null>(getToken() ? readJson<UserInfo>(USER_KEY) : null);
const vipInfo = ref<VipInfo | null>(readJson<VipInfo>(VIP_KEY));
const authModalOpen = ref(false);
const loginLoading = ref(false);
const authError = ref("");
const loginStatusHint = ref("");
const wechatQrImageUrl = ref("");
const loginQrExpired = ref(false);
const vipModalOpen = ref(false);
const vipOrderLoading = ref(false);
const vipError = ref("");
const vipOrder = ref<VipOrder | null>(null);
const vipQrDataUrl = ref("");
const vipWaitHint = ref("");
const syncing = ref(false);
const toast = ref("");
const lastSyncAt = ref(Number(localStorage.getItem(LAST_SYNC_KEY)) || 0);

const SERVICE_PHONE = "18567773119";
const serviceModalOpen = ref(false);
const feedbackModalOpen = ref(false);
const feedbackContent = ref("");
const feedbackImgs = ref<{ fileID: string; preview: string }[]>([]);
const feedbackSubmitting = ref(false);
const feedbackUploading = ref(false);
const feedbackError = ref("");
const feedbackResult = ref<FeedbackSubmitResult | null>(null);
const feedbackList = ref<FeedbackItem[]>([]);
const feedbackListLoading = ref(false);
const feedbackInput = ref<HTMLInputElement | null>(null);

const isVip = computed(() => !!vipInfo.value && vipInfo.value.vip_expire_at > Date.now());
const avatarLoadFailed = ref(false);
const userAvatar = computed(() => {
  const url = currentUser.value?.avatar ?? "";
  if (!url) return "";
  return url.startsWith("http://") ? "https://" + url.slice(7) : url;
});
watch(() => currentUser.value?.avatar, () => { avatarLoadFailed.value = false; });
const vipExpireText = computed(() => {
  const expire = vipInfo.value?.vip_expire_at ?? 0;
  return expire > 0 ? formatDate(expire) : "";
});
const vipPriceText = computed(() => {
  const price = (vipInfo.value?.vip_price ?? 3000) / 100;
  return Number.isInteger(price) ? String(price) : price.toFixed(2);
});

const LOGIN_POLL_INTERVAL = 2000;

let toastTimer: number | undefined;
let loginPollTimer: number | undefined;
let loginExpireTimer: number | undefined;
let vipPollTimer: number | undefined;
let activeLoginTicket = "";
let activeVipOrderId = "";

function setUser(user: UserInfo | null) {
  currentUser.value = user;
  if (user) localStorage.setItem(USER_KEY, JSON.stringify(user));
  else localStorage.removeItem(USER_KEY);
}
function setVip(vip: VipInfo | null) {
  vipInfo.value = vip;
  if (vip) localStorage.setItem(VIP_KEY, JSON.stringify(vip));
  else localStorage.removeItem(VIP_KEY);
}
function showToast(message: string) {
  toast.value = message;
  if (toastTimer) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => { toast.value = ""; }, 2600);
}

// 删除墓碑：记录本机删除过的条目，同步时告知云端，避免已删条目在另一台设备上重新出现
function loadTombstones(): { deleted_todos: Tombstone[]; deleted_memos: Tombstone[] } {
  const data = readJson<{ deleted_todos?: Tombstone[]; deleted_memos?: Tombstone[] }>(TOMBSTONE_KEY);
  return { deleted_todos: data?.deleted_todos ?? [], deleted_memos: data?.deleted_memos ?? [] };
}
function saveTombstones(deletedTodos: Tombstone[], deletedMemos: Tombstone[]) {
  localStorage.setItem(TOMBSTONE_KEY, JSON.stringify({ deleted_todos: deletedTodos, deleted_memos: deletedMemos }));
}
function addTombstone(kind: "todos" | "memos", id: string) {
  const current = loadTombstones();
  const list = kind === "todos" ? current.deleted_todos : current.deleted_memos;
  const date = utcNowString();
  const existing = list.find((item) => item.id === id);
  if (existing) existing.deleted_at = date;
  else list.push({ id, deleted_at: date });
  saveTombstones(current.deleted_todos, current.deleted_memos);
}
function mergeTombstones(first: Tombstone[], second: Tombstone[]): Tombstone[] {
  const map = new Map<string, string>();
  for (const item of [...first, ...second]) {
    if (!item || !item.id || !item.deleted_at) continue;
    const prev = map.get(item.id);
    if (!prev || item.deleted_at > prev) map.set(item.id, item.deleted_at);
  }
  const cutoff = new Date(Date.now() - 90 * 24 * 60 * 60 * 1000).toISOString().slice(0, 19).replace("T", " ");
  return Array.from(map.entries())
    .filter(([, deletedAt]) => deletedAt >= cutoff)
    .map(([id, deleted_at]) => ({ id, deleted_at }));
}

function stopLoginPolling() {
  if (loginPollTimer) {
    window.clearTimeout(loginPollTimer);
    loginPollTimer = undefined;
  }
  if (loginExpireTimer) {
    window.clearTimeout(loginExpireTimer);
    loginExpireTimer = undefined;
  }
  activeLoginTicket = "";
}
// 页面隐藏时暂停登录轮询，恢复可见后立即查询一次，减少无效云函数调用
function scheduleLoginPoll() {
  if (loginPollTimer) {
    window.clearTimeout(loginPollTimer);
    loginPollTimer = undefined;
  }
  if (!authModalOpen.value || !activeLoginTicket || loginQrExpired.value || document.hidden) return;
  loginPollTimer = window.setTimeout(() => { void pollWechatLogin(); }, LOGIN_POLL_INTERVAL);
}
function handleVisibilityChange() {
  if (!document.hidden && authModalOpen.value && activeLoginTicket && !loginQrExpired.value && !loginPollTimer) {
    void pollWechatLogin();
  }
}
function stopVipPolling() {
  if (vipPollTimer) {
    window.clearInterval(vipPollTimer);
    vipPollTimer = undefined;
  }
  activeVipOrderId = "";
}

function clearAccount() {
  stopLoginPolling();
  stopVipPolling();
  setToken("");
  setUser(null);
  setVip(null);
}

async function refreshAccountQuietly() {
  if (!getToken()) return;
  try {
    const info = await fetchMyInfo();
    setUser(info.user);
    setVip(info.vip);
  } catch (err) {
    if (err instanceof ApiError && err.code === 401) clearAccount();
  }
}

// 打开微信扫码登录弹窗（复用 sub_plat 的微信开放平台网站应用扫码登录）
function openAuthModal() {
  authError.value = "";
  loginStatusHint.value = "正在获取微信登录二维码…";
  wechatQrImageUrl.value = "";
  loginQrExpired.value = false;
  authModalOpen.value = true;
  void startWechatLogin();
}
function closeAuthModal() {
  stopLoginPolling();
  authModalOpen.value = false;
  wechatQrImageUrl.value = "";
  loginStatusHint.value = "";
  loginQrExpired.value = false;
}

async function startWechatLogin() {
  stopLoginPolling();
  authError.value = "";
  loginLoading.value = true;
  loginQrExpired.value = false;
  wechatQrImageUrl.value = "";
  loginStatusHint.value = "正在获取微信登录二维码…";
  try {
    const ticket = await createWechatLoginTicket();
    activeLoginTicket = ticket.ticket;
    loginStatusHint.value = "请使用微信扫一扫登录";
    // 直接展示微信官方二维码图片；扫码确认由服务端完成，桌面端不会跳转到其他网站
    wechatQrImageUrl.value = ticket.qrImageUrl;
    scheduleLoginPoll();
    const ttl = (Number(ticket.expiresAt) || Date.now() + 300000) - Date.now();
    // 二维码过期后停止轮询，等待用户手动点击刷新，避免弹窗长时间开启持续消耗云函数资源
    loginExpireTimer = window.setTimeout(() => {
      if (!authModalOpen.value || activeLoginTicket !== ticket.ticket) return;
      stopLoginPolling();
      loginQrExpired.value = true;
      loginStatusHint.value = "二维码已过期，请点击刷新";
    }, Math.max(1000, ttl));
  } catch (err) {
    loginStatusHint.value = "";
    authError.value = errMessage(err);
  } finally {
    loginLoading.value = false;
  }
}

async function pollWechatLogin() {
  loginPollTimer = undefined;
  const ticket = activeLoginTicket;
  if (!ticket) return;
  try {
    const result = await fetchWechatLoginStatus(ticket);
    if (ticket !== activeLoginTicket) return;
    if (result.status === "confirmed") {
      stopLoginPolling();
      setToken(result.token);
      setUser(result.user);
      closeAuthModal();
      showToast("登录成功");
      await refreshAccountQuietly();
      if (isVip.value) await runSync();
      else openVipModal();
      return;
    }
    loginStatusHint.value = result.status === "scanned" ? "已扫码，请在微信中点击确认登录" : "请使用微信扫一扫登录";
  } catch (err) {
    if (ticket !== activeLoginTicket) return;
    const message = (err instanceof ApiError && err.message) || "二维码已失效，请点击刷新";
    stopLoginPolling();
    if (/过期|失效/.test(message)) loginQrExpired.value = true;
    loginStatusHint.value = message;
    return;
  }
  if (ticket === activeLoginTicket) {
    scheduleLoginPoll();
  }
}

function logout() {
  clearAccount();
  showToast("已退出登录");
}

// 联系客服
function openServiceModal() {
  serviceModalOpen.value = true;
}
function closeServiceModal() {
  serviceModalOpen.value = false;
}
async function copyText(text: string, label: string) {
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      await navigator.clipboard.writeText(text);
    } else {
      const input = document.createElement("textarea");
      input.value = text;
      input.style.position = "fixed";
      input.style.opacity = "0";
      document.body.appendChild(input);
      input.select();
      document.execCommand("copy");
      document.body.removeChild(input);
    }
    showToast(`${label}已复制`);
  } catch {
    showToast(`复制失败，请手动复制：${text}`);
  }
}

// 问题反馈（转发到公共反馈平台，登录与未登录用户都可提交）
function readFileAsDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(new Error("读取图片失败"));
    reader.readAsDataURL(file);
  });
}
function loadImageElement(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const image = new Image();
    image.onload = () => resolve(image);
    image.onerror = () => reject(new Error("图片解析失败"));
    image.src = src;
  });
}
// 压缩反馈截图，控制单张体积便于上传
async function compressFeedbackImage(file: File): Promise<string> {
  const dataUrl = await readFileAsDataUrl(file);
  if (file.type === "image/gif" && dataUrl.length <= 600 * 1024) return dataUrl;
  const image = await loadImageElement(dataUrl);
  let width = image.naturalWidth || image.width;
  let height = image.naturalHeight || image.height;
  if (!width || !height) return dataUrl;
  const maxSide = 1280;
  const scale = Math.min(1, maxSide / Math.max(width, height));
  width = Math.max(1, Math.round(width * scale));
  height = Math.max(1, Math.round(height * scale));
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) return dataUrl;
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, width, height);
  ctx.drawImage(image, 0, 0, width, height);
  let quality = 0.82;
  let result = canvas.toDataURL("image/jpeg", quality);
  while (result.length > 700 * 1024 && quality > 0.45) {
    quality -= 0.12;
    result = canvas.toDataURL("image/jpeg", quality);
  }
  return result;
}
function formatFeedbackTime(value?: number) {
  const time = Number(value || 0);
  if (!time) return "";
  const date = new Date(time);
  const pad = (v: number) => String(v).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}
function openFeedbackModal() {
  feedbackError.value = "";
  feedbackModalOpen.value = true;
  void loadFeedbackList();
}
function closeFeedbackModal() {
  feedbackModalOpen.value = false;
  feedbackError.value = "";
}
async function loadFeedbackList() {
  feedbackListLoading.value = true;
  try {
    const result = await fetchFeedbackList();
    feedbackList.value = result.list ?? [];
  } catch {
    // 列表加载失败不打断反馈表单使用
  } finally {
    feedbackListLoading.value = false;
  }
}
function pickFeedbackImages() {
  if (feedbackUploading.value) return;
  if (feedbackImgs.value.length >= 3) {
    showToast("最多上传 3 张图片");
    return;
  }
  feedbackInput.value?.click();
}
async function handleFeedbackFiles(event: Event) {
  const input = event.target as HTMLInputElement;
  const files = Array.from(input.files ?? []);
  input.value = "";
  if (!files.length) return;
  feedbackError.value = "";
  feedbackUploading.value = true;
  try {
    for (const file of files) {
      if (feedbackImgs.value.length >= 3) {
        showToast("最多上传 3 张图片");
        break;
      }
      if (!file.type.startsWith("image/")) continue;
      const dataUrl = await compressFeedbackImage(file);
      const uploaded = await uploadFeedbackImage(dataUrl, file.name);
      feedbackImgs.value.push({ fileID: uploaded.fileID, preview: dataUrl });
    }
  } catch (err) {
    feedbackError.value = `图片上传失败：${errMessage(err)}`;
  } finally {
    feedbackUploading.value = false;
  }
}
function removeFeedbackImage(index: number) {
  feedbackImgs.value.splice(index, 1);
}
function resetFeedbackForm() {
  feedbackResult.value = null;
  feedbackContent.value = "";
  feedbackImgs.value = [];
  feedbackError.value = "";
}
async function handleSubmitFeedback() {
  if (feedbackSubmitting.value) return;
  const content = feedbackContent.value.trim();
  if (content.length < 5) {
    feedbackError.value = "请至少填写 5 个字的反馈内容";
    return;
  }
  if (content.length > 500) {
    feedbackError.value = "反馈内容不能超过 500 个字";
    return;
  }
  feedbackSubmitting.value = true;
  feedbackError.value = "";
  try {
    const result = await submitFeedback({ content, imgs: feedbackImgs.value.map((item) => item.fileID) });
    feedbackResult.value = result;
    feedbackContent.value = "";
    feedbackImgs.value = [];
    void loadFeedbackList();
  } catch (err) {
    feedbackError.value = errMessage(err);
  } finally {
    feedbackSubmitting.value = false;
  }
}

function openVipModal() {
  stopVipPolling();
  vipError.value = "";
  vipOrder.value = null;
  vipQrDataUrl.value = "";
  vipWaitHint.value = "";
  vipModalOpen.value = true;
}
function closeVipModal() {
  stopVipPolling();
  vipModalOpen.value = false;
  vipOrder.value = null;
  vipQrDataUrl.value = "";
  vipError.value = "";
  vipWaitHint.value = "";
}

async function startVipOrder() {
  stopVipPolling();
  vipError.value = "";
  vipOrderLoading.value = true;
  vipQrDataUrl.value = "";
  vipWaitHint.value = "正在创建微信支付订单…";
  try {
    const order = await createVipOrder();
    vipOrder.value = order;
    activeVipOrderId = order.orderId;
    vipQrDataUrl.value = await QRCode.toDataURL(order.codeUrl, { width: 220, margin: 1 });
    vipWaitHint.value = "请使用微信扫码支付，支付完成后自动开通";
    vipPollTimer = window.setInterval(() => { void pollVipOrder(); }, 2000);
  } catch (err) {
    if (err instanceof ApiError && err.code === 401) {
      closeVipModal();
      clearAccount();
      showToast("登录已过期，请重新登录");
      openAuthModal();
      return;
    }
    vipWaitHint.value = "";
    vipError.value = errMessage(err);
  } finally {
    vipOrderLoading.value = false;
  }
}

async function pollVipOrder() {
  const orderId = activeVipOrderId;
  if (!orderId) return;
  try {
    const result = await fetchVipOrderStatus(orderId);
    if (orderId !== activeVipOrderId) return;
    if (result.status === "paid") {
      stopVipPolling();
      setUser(result.user);
      setVip(result.vip);
      closeVipModal();
      showToast("VIP 开通成功");
      await runSync();
    } else if (result.status === "failed") {
      stopVipPolling();
      vipWaitHint.value = "";
      vipError.value = "订单已失效，请重新获取二维码";
    }
  } catch (err) {
    if (orderId !== activeVipOrderId) return;
    if (err instanceof ApiError && err.code === 401) {
      closeVipModal();
      clearAccount();
      showToast("登录已过期，请重新登录");
      openAuthModal();
    }
  }
}

async function handleSync() {
  if (syncing.value) return;
  if (!getToken() || !currentUser.value) {
    openAuthModal();
    return;
  }
  try {
    const info = await fetchMyInfo();
    setUser(info.user);
    setVip(info.vip);
  } catch (err) {
    if (err instanceof ApiError && err.code === 401) {
      clearAccount();
      showToast("登录已过期，请重新登录");
      openAuthModal();
      return;
    }
    showToast(errMessage(err));
    return;
  }
  if (!isVip.value) {
    openVipModal();
    return;
  }
  await runSync();
}

async function runSync() {
  syncing.value = true;
  try {
    const remote = await pullSyncSnapshot();
    const stored = loadTombstones();
    const deletedTodos = mergeTombstones(stored.deleted_todos, remote.deleted_todos ?? []);
    const deletedMemos = mergeTombstones(stored.deleted_memos, remote.deleted_memos ?? []);
    const merged = await invoke<SyncData>("sync_merge", {
      remote: { todos: remote.todos ?? [], memos: remote.memos ?? [] },
      deletedTodos,
      deletedMemos,
    });
    const pushed = await pushSyncSnapshot({
      todos: merged.todos,
      memos: merged.memos,
      deleted_todos: deletedTodos,
      deleted_memos: deletedMemos,
    });
    const finalDeletedTodos = mergeTombstones(deletedTodos, pushed.deleted_todos ?? []);
    const finalDeletedMemos = mergeTombstones(deletedMemos, pushed.deleted_memos ?? []);
    await invoke<SyncData>("sync_merge", {
      remote: { todos: pushed.todos ?? [], memos: pushed.memos ?? [] },
      deletedTodos: finalDeletedTodos,
      deletedMemos: finalDeletedMemos,
    });
    saveTombstones(finalDeletedTodos, finalDeletedMemos);
    lastSyncAt.value = Date.now();
    localStorage.setItem(LAST_SYNC_KEY, String(lastSyncAt.value));
    await load();
    showToast("同步完成");
  } catch (err) {
    if (err instanceof ApiError && err.code === 401) {
      clearAccount();
      showToast("登录已过期，请重新登录");
      openAuthModal();
    } else if (err instanceof ApiError && err.code === 403) {
      await refreshAccountQuietly();
      openVipModal();
    } else {
      showToast(`同步失败：${errMessage(err)}`);
    }
  } finally {
    syncing.value = false;
  }
}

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
    addTombstone("todos", todo.id);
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
    addTombstone("memos", id);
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
  void refreshAccountQuietly();
  remindPollTimer = window.setInterval(() => { void loadTodos(); }, 60000);
  document.addEventListener("visibilitychange", handleVisibilityChange);
});
onUnmounted(() => {
  document.removeEventListener("visibilitychange", handleVisibilityChange);
  if (remindPollTimer) window.clearInterval(remindPollTimer);
  if (toastTimer) window.clearTimeout(toastTimer);
  stopLoginPolling();
  stopVipPolling();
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
      <div class="sidebar-footer">
        <div class="account-panel" :class="{ guest: !currentUser }">
          <button
            v-if="!currentUser"
            class="avatar-btn guest-avatar"
            aria-label="登录账号"
            title="登录账号"
            @click="openAuthModal"
          >
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path fill="currentColor" d="M12 12a4.5 4.5 0 1 0 0-9 4.5 4.5 0 0 0 0 9Zm0 2c-4.42 0-8 2.24-8 5v1h16v-1c0-2.76-3.58-5-8-5Z" />
            </svg>
          </button>
          <template v-else>
            <div class="account-row">
              <span class="avatar-btn account-avatar">
                <img v-if="userAvatar && !avatarLoadFailed" :src="userAvatar" alt="" referrerpolicy="no-referrer" @error="avatarLoadFailed = true" />
                <svg v-else viewBox="0 0 24 24" aria-hidden="true">
                  <path fill="currentColor" d="M12 12a4.5 4.5 0 1 0 0-9 4.5 4.5 0 0 0 0 9Zm0 2c-4.42 0-8 2.24-8 5v1h16v-1c0-2.76-3.58-5-8-5Z" />
                </svg>
              </span>
              <span class="account-name">{{ currentUser.nickname || currentUser.uid }}</span>
              <span v-if="isVip" class="vip-badge" tabindex="0">
                VIP
                <span class="vip-tooltip">VIP 有效期至 {{ vipExpireText }}</span>
              </span>
            </div>
            <div class="account-actions">
              <button class="sync-btn" :disabled="syncing" @click="handleSync">{{ syncing ? '同步中…' : '同步' }}</button>
              <button class="link-btn" @click="logout">退出</button>
            </div>
            <div v-if="lastSyncAt" class="sync-time">上次同步 {{ formatSyncTime(lastSyncAt) }}</div>
          </template>
        </div>
        <div class="help-links">
          <button class="help-link" @click="openServiceModal">联系客服</button>
          <span class="help-sep">·</span>
          <button class="help-link" @click="openFeedbackModal">问题反馈</button>
        </div>
        <div class="version-line">版本 {{ appVersion || '读取中…' }}</div>
      </div>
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

    <div v-if="authModalOpen" class="modal-mask" @click.self="closeAuthModal">
      <div class="modal">
        <div class="modal-head">
          <strong>微信扫码登录</strong>
          <button class="modal-close" aria-label="关闭" @click="closeAuthModal">×</button>
        </div>
        <p class="modal-desc">使用微信扫描二维码登录账号，登录后可开通 VIP 同步待办和备忘录。</p>
        <div class="wechat-qr-box">
          <img v-if="wechatQrImageUrl && !loginQrExpired" class="wechat-qr" :src="wechatQrImageUrl" alt="微信登录二维码" />
          <div v-else class="qr-placeholder">{{ loginQrExpired ? '二维码已过期，请点击下方按钮刷新' : (loginStatusHint || '加载中…') }}</div>
        </div>
        <p v-if="wechatQrImageUrl && !loginQrExpired" class="login-hint">{{ loginStatusHint }}</p>
        <p v-if="authError" class="form-error">{{ authError }}</p>
        <button class="primary" :disabled="loginLoading" @click="startWechatLogin">{{ loginLoading ? '正在获取…' : '刷新二维码' }}</button>
      </div>
    </div>

    <div v-if="vipModalOpen" class="modal-mask" @click.self="closeVipModal">
      <div class="modal vip-modal">
        <div class="modal-head">
          <strong>{{ isVip ? '续费 VIP 会员' : '开通 VIP 会员' }}</strong>
          <button class="modal-close" aria-label="关闭" @click="closeVipModal">×</button>
        </div>
        <p v-if="isVip" class="vip-current">当前 VIP 有效期至 {{ vipExpireText }}</p>
        <div class="vip-card">
          <div class="vip-price"><span class="vip-amount">¥{{ vipPriceText }}</span><span class="vip-unit">/ 年</span></div>
          <ul class="vip-perks">
            <li>待办清单与备忘录云端同步</li>
            <li>多设备数据自动合并</li>
            <li>专属 VIP 标识</li>
          </ul>
        </div>
        <div v-if="vipOrder && vipQrDataUrl" class="vip-pay">
          <img class="wechat-qr" :src="vipQrDataUrl" alt="微信支付二维码" />
          <p class="login-hint">{{ vipWaitHint }}</p>
        </div>
        <p v-else-if="vipOrderLoading" class="login-hint">{{ vipWaitHint }}</p>
        <p v-if="vipError" class="form-error">{{ vipError }}</p>
        <button class="primary" :disabled="vipOrderLoading" @click="startVipOrder">
          {{ vipOrderLoading ? '正在创建订单…' : (vipOrder ? '重新获取二维码' : `微信扫码开通 ¥${vipPriceText}/年`) }}
        </button>
      </div>
    </div>

    <div v-if="serviceModalOpen" class="modal-mask" @click.self="closeServiceModal">
      <div class="modal">
        <div class="modal-head">
          <strong>联系客服</strong>
          <button class="modal-close" aria-label="关闭" @click="closeServiceModal">×</button>
        </div>
        <p class="modal-desc">使用中遇到问题或有任何建议，欢迎随时联系我们。</p>
        <div class="service-card">
          <div class="service-row">
            <span class="service-label">客服电话</span>
            <span class="service-value">{{ SERVICE_PHONE }}</span>
            <button class="copy-btn" @click="copyText(SERVICE_PHONE, '客服电话')">复制</button>
          </div>
          <div class="service-row">
            <span class="service-label">微信号</span>
            <span class="service-value">{{ SERVICE_PHONE }}</span>
            <button class="copy-btn" @click="copyText(SERVICE_PHONE, '微信号')">复制</button>
          </div>
          <p class="service-note">电话与微信同号，添加微信时请备注「小小清单」。</p>
        </div>
        <button class="primary" @click="closeServiceModal">知道了</button>
      </div>
    </div>

    <div v-if="feedbackModalOpen" class="modal-mask" @click.self="closeFeedbackModal">
      <div class="modal feedback-modal">
        <div class="modal-head">
          <strong>问题反馈</strong>
          <button class="modal-close" aria-label="关闭" @click="closeFeedbackModal">×</button>
        </div>

        <template v-if="feedbackResult">
          <div class="feedback-success">
            <div class="feedback-success-title">反馈已提交{{ feedbackResult.no ? ' · 编号 ' + feedbackResult.no : '' }}</div>
            <p class="modal-desc">平台管理员已收到通知，回复后可在这里查看。</p>
            <div class="feedback-result-text">{{ feedbackResult.content }}</div>
          </div>
          <div class="feedback-actions">
            <button class="primary" @click="resetFeedbackForm">再提一条</button>
            <button class="ghost-btn" @click="closeFeedbackModal">关闭</button>
          </div>
        </template>

        <template v-else>
          <p class="modal-desc">遇到问题或有改进建议，请描述具体操作步骤或现象，我们会尽快处理。</p>
          <textarea
            v-model="feedbackContent"
            class="feedback-textarea"
            maxlength="500"
            placeholder="请描述遇到的问题或建议（至少 5 个字）"
          ></textarea>
          <div class="feedback-counter">{{ feedbackContent.length }}/500</div>
          <div class="feedback-img-head">
            <span>截图（选填，最多 3 张）</span>
            <button class="link-btn" :disabled="feedbackUploading || feedbackImgs.length >= 3" @click="pickFeedbackImages">
              {{ feedbackUploading ? '上传中…' : '添加图片' }}
            </button>
            <input ref="feedbackInput" type="file" accept="image/*" multiple hidden @change="handleFeedbackFiles" />
          </div>
          <div v-if="feedbackImgs.length" class="feedback-imgs">
            <div v-for="(item, index) in feedbackImgs" :key="item.fileID" class="feedback-img">
              <img :src="item.preview" alt="反馈截图" />
              <button class="feedback-img-del" aria-label="删除图片" @click="removeFeedbackImage(index)">×</button>
            </div>
          </div>
          <p v-if="feedbackError" class="form-error">{{ feedbackError }}</p>
          <div class="feedback-actions">
            <button class="primary" :disabled="feedbackSubmitting || feedbackUploading" @click="handleSubmitFeedback">
              {{ feedbackSubmitting ? '提交中…' : '提交反馈' }}
            </button>
            <button class="ghost-btn" @click="closeFeedbackModal">取消</button>
          </div>
        </template>

        <div class="feedback-history">
          <div class="feedback-history-head">
            <span>我的反馈记录</span>
            <button class="link-btn" @click="loadFeedbackList">刷新</button>
          </div>
          <p v-if="feedbackListLoading" class="feedback-empty">加载中…</p>
          <p v-else-if="!feedbackList.length" class="feedback-empty">暂无反馈记录</p>
          <div v-for="row in feedbackList" :key="row._id || row.no || row.create_time" class="feedback-item">
            <div class="feedback-item-top">
              <span class="feedback-item-no">{{ row.no || row._id }}</span>
              <span class="feedback-status" :class="{ replied: row.status === 'replied' }">
                {{ row.status === 'replied' ? '已回复' : '待处理' }}
              </span>
            </div>
            <div v-if="row.create_time" class="feedback-item-time">{{ formatFeedbackTime(row.create_time) }}</div>
            <div class="feedback-item-content">{{ row.content }}</div>
            <div v-if="row.imgs && row.imgs.length" class="feedback-item-imgs">
              <img v-for="(img, index) in row.imgs" :key="index" :src="img" alt="反馈图片" />
            </div>
            <div v-if="row.reply" class="feedback-reply">
              <div class="feedback-reply-label">管理员回复{{ row.replied_by ? '（' + row.replied_by + '）' : '' }}</div>
              <div class="feedback-reply-text">{{ row.reply }}</div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <div v-if="toast" class="toast">{{ toast }}</div>
  </div>
</template>