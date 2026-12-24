// SPDX-License-Identifier: MIT
// W14 wire identities are opaque strings; timestamps are Unix milliseconds.
export type Id = string;
export type Rating = "again" | "hard" | "good" | "easy";
export type Scope = { all: true } | { deck_id: Id };
export type StudyError = "study_unavailable" | "collection_busy" | "preset_unsupported" | "fsrs_policy_pending" | "fsrs_prepare_failed" | "clock_inconsistent" | "storage_unavailable" | "session_gone" | "generation_changed" | "undo_unavailable" | "note_conflict" | "not_found" | "invalid_request";
export type Reply<T> = { data: T } | { error: { code: StudyError; field?: string } };
export interface Counts { new: number; learning: number; review: number }
export interface DeckNode { deck_id: Id; name: string; filtered: boolean; counts: Counts; total_cards: number; suspended: number; buried: number; children: DeckNode[] }
export interface DayActivity { day: number; new: number; learning: number; review: number }
export interface OverviewRequest { minutes_west: number }
export interface Overview { generation: Id; server_now: number; decks: DeckNode[]; waiting: Counts; estimated_seconds: number; next_learning_at: number | null; next_day_at: number; studied_today: { cards: number; milliseconds: number }; activity: DayActivity[] }
export interface AudioItem { index: number; media_name: string | null }
export interface StudyCard {
  card_id: Id; note_id: Id; note_revision: Id; kind: "new" | "learning" | "review";
  state_token: Id; render_key: Id; practice: boolean; labels: Record<Rating, string>; predicted_next: Record<Rating, Id | null>;
  flag: 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7; marked: boolean; note_card_count: number;
  question_html: string; answer_html: string; css: string; body_class: string; typed_answer: boolean; typed_correct?: string;
  typed_mode?: "plain" | "nc"; typed_case_insensitive?: boolean; typed_font?: string; typed_size?: number;
  review_extra?: string;
  media: string[]; audio: { question: AudioItem[]; answer: AudioItem[]; autoplay: boolean }; max_answer_milliseconds: number;
}
export interface UndoStep { step_id: Id; name: string }
export type SessionState = { kind: "active" } | { kind: "waiting"; ready_at: number } | { kind: "finished"; more_ready: boolean };
export interface Head { cards: StudyCard[]; server_now: number; counts: Counts; state: SessionState; valid_until: number; undo: UndoStep | null; redo: UndoStep | null }
export interface PrepareRequest { generation: Id }
export interface StartRequest { generation: Id; scope: Scope; minutes_west: number }
export type Recovery = { scope: Scope } | { practice_deck_id: Id };
export interface ResumeMetadata { session_id: Id; generation: Id; recovery: Recovery | null }
export interface ResumeRequest { session_id: Id | null; generation: Id | null; recovery: Recovery | null; minutes_west: number }
export type ResumeReply = { result: "resumed"; started: Started } | { result: "expired" | "displaced" };
export interface Started { session_id: Id; generation: Id; head: Head; resumed: boolean; studied: { cards: number; answers: number; milliseconds: number }; time_limit_seconds: number | null; recovery?: Recovery }
export type ReceiptStarted = Omit<Started, "head"> & { head: null };
export interface RefreshRequest { session_id: Id; minutes_west: number; shown_card_id: Id | null }
export interface Refreshed { head: Head; shown: "unchanged" | "relabelled" | "redrawn" | "gone"; day_changed: boolean; last_answer_id: Id | null }
export interface AnswerRequest { session_id: Id; minutes_west: number; answer_id: Id; card_id: Id; state_token: Id; render_key: Id; rating: Rating; answered_at: number; taken_milliseconds: number }
export interface Leech { card_id: Id; question: string; lapses: number; suspended: boolean }
export type Answered = ({ result: "accepted"; day_changed: boolean; time_limit_reached: boolean; leech: Leech | null } | { result: "changed" | "not_current" }) & { head: Head | null; session_id?: Id };
export type Action = { kind: "flag"; card_id: Id; flag: StudyCard["flag"] } | { kind: "mark"; note_id: Id; marked: boolean }
  | { kind: "bury_card" | "suspend_card"; card_id: Id } | { kind: "bury_note" | "suspend_note"; note_id: Id }
  | { kind: "set_due"; card_id: Id; days: string } | { kind: "forget"; card_id: Id; restore_position: boolean; reset_counts: boolean }
  | { kind: "delete_note"; note_id: Id; note_revision: Id; note_card_count: number };
export interface ActionRequest { session_id: Id; action_id: Id; action: Action }
export interface HistoryRequest { session_id: Id; step_id: Id }
export interface HeadReply { head: Head | null }
export type DeckAction = { kind: "unbury" | "rebuild" | "return_cards"; deck_id: Id };
export interface DeckActionRequest { generation: Id; action_id: Id; action: DeckAction; minutes_west: number }
export type CustomStudy = { kind: "more_new"; count: number } | { kind: "ahead" | "forgotten"; days: number } | { kind: "practice" };
export interface CustomRequest { generation: Id; action_id: Id; deck_id: Id; custom: CustomStudy; minutes_west: number }
export type CustomReply = { result: "started"; started: Started | ReceiptStarted } | { result: "no_cards" };
export interface CardInfoRequest { card_id: Id }
export interface CardInfo { deck: string; note_type: string; card_type: string; state: "new" | "learning" | "review" | "suspended" | "buried"; added_at: number; due: string | null; interval: string | null; reviews: number; lapses: number; history: { at: number; rating: Rating | null; interval: string; milliseconds: number }[] }
export interface SyncedSettings { show_play_buttons: boolean; interrupt_audio: boolean; learn_ahead_minutes: number; rollover_hour: number }
export type SettingsRequest = { changes: Record<string, never> } | { changes: Partial<SyncedSettings>; minutes_west: number; generation: Id };
export interface EndRequest { session_id: Id }
export interface MediaRequest { session_id: Id; name: string }
export type ToFrame = { m: "show"; key: string; side: "question" | "answer"; html: string; css: string; review_extra?: string; body_class: string; dark: boolean; zoom: number; media: { name: string; type: string; bytes: ArrayBuffer }[] } | { m: "audio_state"; playing: number | null };
export type FromFrame = { m: "ready" } | { m: "shown"; key: string; side: "question" | "answer" }
  | { m: "tap"; key: string; x: number } | { m: "key"; key: string; typed: string; code: string; shift: boolean; alt: boolean; ctrl: boolean; meta: boolean }
  | { m: "typed"; key: string; text: string } | { m: "play"; key: string; side: "question" | "answer"; index: number }
  | { m: "link"; key: string; href: string } | { m: "blocked_remote" | "script_error"; key: string };
