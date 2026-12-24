// How full the conversation is, and when to say so. The count comes from Rust at the end of each
// turn: the tokens the conversation takes at the start of the next one (system message, earlier
// turns, this turn's question and answer), against the context length the model was loaded with.

import type { AssistantContextUse } from "./types";

/** A chat is called long once the conversation takes this share of the context window. */
export const CONTEXT_WARN_SHARE = 0.8;

/**
 * Share of the context window the conversation takes, 0 to 1, or null when it is not known or no
 * longer applies. A count belongs to the context length it was made under: after a reload with
 * another length (`serverCtx`) it says nothing about the new window.
 */
export function contextShare(use: AssistantContextUse | null | undefined, serverCtx?: number | null): number | null {
  if (!use || !Number.isFinite(use.tokens) || !Number.isFinite(use.ctx_size) || use.tokens < 0 || use.ctx_size <= 0) return null;
  if (serverCtx != null && serverCtx !== use.ctx_size) return null;
  return use.tokens / use.ctx_size;
}

/** The notice to show once the conversation is 80% full, or null while there is room. */
export function contextWarning(
  use: AssistantContextUse | null | undefined,
  what: "chat" | "conversation",
  serverCtx?: number | null,
): string | null {
  const share = contextShare(use, serverCtx);
  if (share === null || share < CONTEXT_WARN_SHARE) return null;
  const percent = Math.min(100, Math.round(share * 100));
  return `This ${what} is getting long (${percent}% full). Please start a new chat for a better experience: long chats may become less accurate.`;
}

/** The latest count. A turn that was stopped or failed carries none, so the earlier one stays. */
export function nextContextUse(
  previous: AssistantContextUse | null,
  payload: { context?: AssistantContextUse | null },
): AssistantContextUse | null {
  const next = payload.context;
  return contextShare(next) === null ? previous : (next as AssistantContextUse);
}
