// Runs in the Neo SDK sandbox. Inputs are JSON literals generated locally.
const same = pages => pages.filter(p => typeof p.url === 'string' &&
  (p.url === target || p.url.startsWith(target+'?') || p.url.startsWith(target+'#')));
let pages = await browser.pages.list();
let matching = same(pages);
if (matching.length > 1) {
  return {status:"blocked", reason:"multiple_matching_tabs"};
}
if (matching.length === 1 && matching[0].url !== target) {
  return {status:'blocked',reason:'chat_url_variant'};
}
// The locally configured exact chat URL authorizes use of its existing user-owned tab, never another agent's.
if (matching.length === 1 && !['mine','user'].includes(matching[0].ownership)) return {status:'blocked',reason:'chat_not_ready_or_login_required'};
let page = matching.length === 1 ? browser.page(matching[0].pageId) : await browser.open(target);
const inspect = async () => {
  const result = await page.evaluateInPage((text) => {
    const editor = document.querySelector('#prompt-textarea');
    const send = document.querySelector('[data-testid="send-button"]');
    const stop = document.querySelector('[data-testid="stop-button"],button[aria-label="Stop generating"]');
    const users = [...document.querySelectorAll('[data-message-author-role="user"]')];
    const visible = el => Boolean(el && el.getClientRects().length && el.getAttribute("aria-hidden") !== "true");
    const norm = s => String(s || "").replace(/\r\n/g,"\n").trim();
    const last = users.length ? users[users.length-1] : null;
    return {
      url: location.href,
      editor: Boolean(visible(editor) && editor.isContentEditable),
      editorFocused: Boolean(editor && (document.activeElement === editor || editor.contains(document.activeElement))),
      sendFocused: Boolean(send && (document.activeElement === send || send.contains(document.activeElement))),
      draft: editor ? norm(editor.innerText || editor.textContent) : null,
      send: Boolean(visible(send) && !send.disabled && send.getAttribute("aria-disabled") !== "true"),
      stop: visible(stop),
      dialogs: [...document.querySelectorAll('[role="dialog"],[aria-modal="true"]')].some(visible),
      userCount: users.length,
      lastMatches: Boolean(last && norm(last.innerText || last.textContent) === norm(text))
    };
  }, message);
  if (!result || !result.value || typeof result.value.url !== "string") {
    throw new Error("Unrecognized Neo inspection response");
  }
  return result.value;
};
let s = await inspect();
if (s.url !== target || s.dialogs) {
  return {status:"blocked", reason:"chat_not_ready_or_login_required"};
}
if (s.stop) return {status:"retry", reason:"generation_in_progress"};
if (!s.editor) return {status:"blocked",reason:"chat_not_ready_or_login_required"};
if (s.draft !== "") return {status:"blocked", reason:"existing_draft"};
const snap = await page.snapshot({mode:"interactive"});
if (snap.url !== target || snap.partial) return {status:"blocked",reason:"snapshot_incomplete"};
const refs = (snapshot, pattern) => snapshot.text.split("\n")
  .filter(line => pattern.test(line)).map(line => line.match(/\[ref=(e\d+)\]/)?.[1]).filter(Boolean);
const editorRefs = refs(snap, /\btextbox\b/i);
if (editorRefs.length !== 1) return {status:"blocked",reason:"composer_ref_ambiguous"};
if (dryRun) return {status:"dry_run", reason:"composer_ready_no_write"};
// Recheck immediately before the first write.
s = await inspect();
if (s.url !== target || !s.editor || s.stop || s.dialogs || s.draft !== "") {
  return {status:"blocked",reason:"chat_changed_before_input"};
}
const initialCount = s.userCount;
await page.focus(editorRefs[0]);
s = await inspect();
if (!s.editorFocused || s.url !== target || s.draft !== "" || s.stop || s.dialogs) {
  return {status:"blocked",reason:"composer_focus_not_verified"};
}
await page.insertText(message);
s = await inspect();
if (s.url !== target || s.stop || s.dialogs || !s.send || s.draft !== message) {
  return {status:"uncertain",reason:"draft_written_send_not_verified"};
}
const ready = await page.snapshot({mode:"interactive"});
const buttons = refs(ready, /\bbutton\b.*(?:send prompt|send message|send)\b/i);
if (ready.url !== target || ready.partial || buttons.length !== 1) {
  return {status:"uncertain",reason:"send_ref_ambiguous_draft_retained"};
}
s = await inspect();
if (s.url !== target || s.stop || s.dialogs || !s.send || s.draft !== message) {
  return {status:"uncertain",reason:"chat_changed_after_input"};
}
await page.focus(buttons[0]);
s = await inspect();
if (!s.sendFocused || s.url !== target || s.stop || s.dialogs || !s.send || s.draft !== message) {
  return {status:"uncertain",reason:"send_focus_not_verified"};
}
await page.click(buttons[0]);
// Native click may return before the optimistic user message is rendered.
await page.waitForSelector('[data-testid="stop-button"],button[aria-label="Stop generating"]', {timeout: 3000});
const after = await inspect();
if (after.url === target && after.userCount > initialCount && after.lastMatches && after.draft === "") {
  return {status:"succeeded",reason:"new_user_message_observed"};
}
return {status:"uncertain",reason:"click_dispatched_delivery_not_confirmed"};
