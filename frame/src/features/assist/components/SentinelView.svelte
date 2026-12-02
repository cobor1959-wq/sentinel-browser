<script lang="ts">
  import { tabs } from "$domain/tabs";
  import { commands, type SentinelStatusV1 } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import Button from "$shared/ui/Button";
  import Field from "$shared/ui/Field";
  import Icon from "$shared/ui/Icon";
  import { ArrowLeft01Icon } from "../lib/icons";

  let { onback }: { onback: () => void } = $props();

  let status = $state.raw<SentinelStatusV1 | null>(null);
  let goal = $state("");
  let model = $state("");
  let refused = $state(false);
  const tab = $derived(tabs.activeId() ?? null);
  const running = $derived(status?.task?.state === "running");

  async function refresh() {
    try {
      const next = await commands.sentinelStatus();
      if (!status || status.model !== next.model) model = next.model;
      status = next;
    } catch {
      status = null;
    }
  }

  // Poll while a task runs; the agent's answer arrives with the status.
  $effect(() => {
    void refresh();
    if (!running) return;
    const timer = setInterval(() => void refresh(), 1000);
    return () => clearInterval(timer);
  });

  async function start() {
    if (!tab) return;
    refused = !(await commands.sentinelResearchStart(tab, goal).catch(() => false));
    await refresh();
  }

  async function cancel() {
    await commands.sentinelResearchCancel().catch(() => false);
    await refresh();
  }

  async function saveModel() {
    await commands.sentinelSetModel(model.trim()).catch(() => false);
    await refresh();
  }
</script>

<section class="sheet" aria-label={m.sentinel_title()}>
  <header>
    <button type="button" class="back" onclick={onback}
      ><Icon icon={ArrowLeft01Icon} size={15} strokeWidth={1.9} />{m.sentinel_title()}</button
    >
  </header>
  {#if status && !status.available}
    <p class="note">{m.sentinel_unavailable()}</p>
  {:else if status}
    <p class="note">{m.sentinel_intro()}</p>
    {#if status.localOnly}<p class="badge">{m.sentinel_local_only()}</p>{/if}
    <div class="row">
      <Field label={m.sentinel_model_label()} bind:value={model} disabled={running} />
      <Button
        size="compact"
        disabled={running || !model.trim() || model.trim() === status.model}
        onclick={() => void saveModel()}>{m.sentinel_model_save()}</Button
      >
    </div>
    <Field
      label={m.sentinel_goal_label()}
      placeholder={m.sentinel_goal_placeholder()}
      maxlength={1000}
      bind:value={goal}
      disabled={running}
    />
    <div class="actions">
      {#if running}
        <span class="working">{m.sentinel_running()}</span>
        <Button variant="danger" onclick={() => void cancel()}>{m.sentinel_cancel()}</Button>
      {:else}
        <Button variant="primary" disabled={!tab} onclick={() => void start()}
          >{m.sentinel_start()}</Button
        >
      {/if}
    </div>
    {#if !tab}<p class="note">{m.sentinel_no_tab()}</p>{/if}
    {#if refused}<p class="note">{m.sentinel_start_refused()}</p>{/if}
    {#if status.task?.state === "completed" && status.task.summary}
      <h3>{m.sentinel_answer()}</h3>
      <!-- The agent's answer is untrusted: plain text only, never HTML. -->
      <p class="answer">{status.task.summary}</p>
    {:else if status.task?.state === "cancelled"}
      <p class="note">{m.sentinel_cancelled()}</p>
    {:else if status.task?.state === "failed"}
      <p class="note">{m.sentinel_failed({ code: status.task.code ?? "error" })}</p>
    {/if}
  {/if}
</section>

<style>
  .sheet {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 10px;
    min-block-size: 0;
    overflow: auto;
    padding: 0 12px 12px;
  }

  header {
    padding: 0 0 2px;
  }

  .back {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    max-inline-size: 100%;
    block-size: 28px;
    padding: 0 10px 0 6px;
    border: 0;
    border-radius: var(--radius-capsule);
    background: transparent;
    color: var(--color-text);
    font: inherit;
    font-size: 13px;
    font-weight: 550;
    cursor: default;
  }

  .back:hover {
    background: var(--color-fill-hover);
  }

  .back:focus-visible {
    outline: 2px solid var(--color-ring);
  }

  .note {
    margin: 0;
    color: var(--color-muted);
    font-size: 13px;
    line-height: 1.45;
  }

  .badge {
    align-self: flex-start;
    margin: 0;
    padding: 2px 8px;
    border-radius: var(--radius-capsule);
    background: var(--color-fill-hover);
    color: var(--color-text);
    font-size: 12px;
    font-weight: 550;
  }

  .row {
    display: flex;
    align-items: flex-end;
    gap: 8px;
  }

  .row > :global(.ui-field) {
    flex: 1;
  }

  .actions {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .working {
    color: var(--color-muted);
    font-size: 13px;
  }

  h3 {
    margin: 6px 0 0;
    font-size: 13px;
    font-weight: 600;
  }

  .answer {
    margin: 0;
    color: var(--color-text);
    font-size: 13px;
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
