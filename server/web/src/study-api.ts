// SPDX-License-Identifier: MIT
import { api, ApiError } from "./api";
import type { ActionRequest, Answered, AnswerRequest, CardInfo, CardInfoRequest, CustomReply, CustomRequest, DeckActionRequest, EndRequest, HeadReply, HistoryRequest, MediaRequest, Overview, OverviewRequest, PrepareRequest, Refreshed, RefreshRequest, ResumeReply, ResumeRequest, SettingsRequest, Started, StartRequest, SyncedSettings } from "./study-types";
type Calls = {
  overview: [OverviewRequest, Overview]; prepare: [PrepareRequest, null]; start: [StartRequest, Started]; refresh: [RefreshRequest, Refreshed];
  resume: [ResumeRequest, ResumeReply];
  answer: [AnswerRequest, Answered]; action: [ActionRequest, HeadReply]; undo: [HistoryRequest, HeadReply]; redo: [HistoryRequest, HeadReply];
  "deck-action": [DeckActionRequest, null]; custom: [CustomRequest, CustomReply]; "card-info": [CardInfoRequest, CardInfo]; settings: [SettingsRequest, SyncedSettings]; end: [EndRequest, null];
};
export function studyApi<K extends keyof Calls>(name: K, body: Calls[K][0], account: string, signal?: AbortSignal): Promise<Calls[K][1]> {
  return api<Calls[K][1]>(`/api/me/study/${name}`, body, signal, account);
}
export async function studyMedia(body: MediaRequest, account: string, signal: AbortSignal): Promise<Blob> {
  let response: Response;
  try { response = await fetch("/api/me/study/media", { method: "POST", credentials: "same-origin", cache: "no-store", redirect: "error", signal,
    headers: { "Content-Type": "application/json", "X-Meguri-Expected-Account": account }, body: JSON.stringify(body) }); }
  catch { throw new ApiError("connection_lost"); }
  if (!response.ok) {
    let code = "invalid_response";
    try { const value = await response.json() as { error?: { code?: string } }; if (typeof value.error?.code === "string") code = value.error.code; } catch { /* No response body is ever logged. */ }
    throw new ApiError(code, response.status);
  }
  return response.blob();
}
export const minutesWest = () => new Date().getTimezoneOffset();
export const requestId = () => crypto.randomUUID();
