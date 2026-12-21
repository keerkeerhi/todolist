export type UserInfo = {
  uid: string;
  nickname: string;
  avatar: string;
};

export type VipInfo = {
  is_vip: boolean;
  vip_expire_at: number;
  vip_price: number;
  vip_days: number;
};

export type LoginTicket = {
  ticket: string;
  qrImageUrl: string;
  expiresAt: number;
  pollInterval: number;
};

export type LoginTicketStatus =
  | { status: "pending" | "scanned"; expiresAt: number }
  | { status: "confirmed"; token: string; tokenExpired: number; user: UserInfo };

export type VipOrder = {
  orderId: string;
  orderno: string;
  codeUrl: string;
  amount: number;
  vip_days: number;
};

export type VipOrderStatus = {
  status: "pending" | "paid" | "failed";
  order: { orderId: string; orderno: string; amount: number; paid_at: number; created_at: number };
  vip: VipInfo;
  user: UserInfo;
};

export type SyncTodo = {
  id: string;
  title: string;
  completed: number;
  position: number;
  created_at: string;
  updated_at: string;
};

export type SyncMemo = {
  id: string;
  title: string;
  body: string;
  created_at: string;
  updated_at: string;
};

export type Tombstone = { id: string; deleted_at: string };

export type SyncSnapshot = {
  todos: SyncTodo[];
  memos: SyncMemo[];
  deleted_todos: Tombstone[];
  deleted_memos: Tombstone[];
  updated_at?: number;
};

export type SyncData = { todos: SyncTodo[]; memos: SyncMemo[] };

export type FeedbackItem = {
  _id?: string;
  no?: string;
  content: string;
  imgs?: string[];
  status?: string;
  reply?: string;
  replied_by?: string;
  replied_at?: number;
  create_time?: number;
};

export type FeedbackSubmitResult = {
  feedbackId: string;
  no: string;
  status: string;
  username: string;
  content: string;
  imgs: string[];
};

// 收到云函数 URL 后填到这里，例如 https://env-xxx.dev-hz.cloudbasefunction.cn/todo
export const API_BASE = "https://env-00jy771x3w6a.dev-hz.cloudbasefunction.cn/todo";

function getApiBase(): string {
  const override = localStorage.getItem("todo_api_base") || "";
  return (override || API_BASE).replace(/\/+$/, "");
}

const TOKEN_KEY = "todo_account_token";

export function getToken(): string {
  return localStorage.getItem(TOKEN_KEY) ?? "";
}

export function setToken(token: string) {
  if (token) localStorage.setItem(TOKEN_KEY, token);
  else localStorage.removeItem(TOKEN_KEY);
}

export class ApiError extends Error {
  code: number;
  constructor(code: number, message: string) {
    super(message);
    this.code = code;
  }
}

export async function apiRequest<T>(action: string, data: Record<string, unknown> = {}): Promise<T> {
  const base = getApiBase();
  if (!base) throw new ApiError(-1, "同步服务地址尚未配置");
  let response: Response;
  try {
    response = await fetch(`${base}/${action}`, {
      method: "POST",
      headers: { "content-type": "application/json", "x-token": getToken() },
      body: JSON.stringify(data),
    });
  } catch {
    throw new ApiError(-1, "网络连接失败，请检查网络后重试");
  }
  let payload: { code?: number; data?: T; message?: string };
  try {
    payload = await response.json();
  } catch {
    throw new ApiError(-1, "服务响应异常，请稍后重试");
  }
  if (!payload || typeof payload.code !== "number") {
    throw new ApiError(-1, payload?.message || "服务响应异常");
  }
  if (payload.code !== 0) {
    throw new ApiError(payload.code, payload.message || "请求失败");
  }
  return payload.data as T;
}

export function createWechatLoginTicket() {
  return apiRequest<LoginTicket>("auth/wechat_ticket_pub");
}

export function fetchWechatLoginStatus(ticket: string) {
  return apiRequest<LoginTicketStatus>("auth/wechat_status_pub", { ticket });
}

export function fetchMyInfo() {
  return apiRequest<{ user: UserInfo; vip: VipInfo }>("auth/my_info");
}

export function createVipOrder() {
  return apiRequest<VipOrder>("vip/create_order");
}

export function fetchVipOrderStatus(orderId: string) {
  return apiRequest<VipOrderStatus>("vip/order_status", { orderId });
}

export function pullSyncSnapshot() {
  return apiRequest<SyncSnapshot>("sync/pull");
}

export function pushSyncSnapshot(payload: {
  todos: SyncTodo[];
  memos: SyncMemo[];
  deleted_todos: Tombstone[];
  deleted_memos: Tombstone[];
}) {
  return apiRequest<SyncSnapshot>("sync/push", payload);
}

// 未登录用户使用本机固定的访客标识提交/查看反馈
const GUEST_ID_KEY = "todo_guest_id";

export function getGuestId(): string {
  let id = localStorage.getItem(GUEST_ID_KEY) ?? "";
  if (!/^guest_[a-zA-Z0-9_-]{8,64}$/.test(id)) {
    const random = typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
      ? crypto.randomUUID().replace(/-/g, "")
      : Math.random().toString(36).slice(2) + Date.now().toString(36) + Math.random().toString(36).slice(2);
    id = `guest_${random.slice(0, 24)}`;
    localStorage.setItem(GUEST_ID_KEY, id);
  }
  return id;
}

export function submitFeedback(payload: { content: string; imgs?: string[] }) {
  return apiRequest<FeedbackSubmitResult>("feedback/submit_pub", {
    ...payload,
    guestId: getGuestId(),
  });
}

export function fetchFeedbackList(pageSize = 20) {
  return apiRequest<{ list: FeedbackItem[] }>("feedback/my_list_pub", {
    pageSize,
    guestId: getGuestId(),
  });
}

export function uploadFeedbackImage(dataUrl: string, fileName = "") {
  return apiRequest<{ fileID: string }>("feedback/upload_pub", {
    dataUrl,
    fileName,
    guestId: getGuestId(),
  });
}
