<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import type { WorkDecisionChoiceV1 } from "$shared/ipc/bindings";
  import { WorkDecisionSession } from "$domain/work-decision";
  import SegmentedControl from "$shared/ui/SegmentedControl";
  import SettingsGroup from "$shared/ui/SettingsGroup";
  import SettingsRow from "$shared/ui/SettingsRow";
  import {
    decisionChoices,
    decisionDetail,
    decisionDisclosure,
    decisionLabel,
  } from "../lib/work-decisions";
  let { profile }: { profile: string } = $props();
  let session = $state.raw<WorkDecisionSession | null>(null);
  $effect(() => {
    const owner = new WorkDecisionSession(profile);
    session = owner;
    void owner.start();
    return () => owner.dispose();
  });
  let preference = $derived(session?.preference ?? null);
  // Native runs an older Recommended as Standard; show what runs.
  let choice = $derived<WorkDecisionChoiceV1>(preference?.effective ?? "standard");
  let options = $derived(decisionChoices.map((value) => ({ value, label: decisionLabel(value) })));
</script>

<SettingsGroup title={m.ai_jev_group()}>
  <SettingsRow
    settingId="work.decisions"
    title={m.settings_decisions()}
    description={m.settings_decisions_desc()}
  >
    <SegmentedControl
      label={m.settings_decisions()}
      {options}
      value={choice}
      disabled={!preference || session?.busy}
      onchange={(value) => void session?.choose(value as WorkDecisionChoiceV1)}
    />
  </SettingsRow>
</SettingsGroup>
{#if session?.unavailable}<p class="decisions-note" role="alert">
    {m.settings_decisions_unavailable()}
  </p>{:else if preference}<p class="decisions-note">
    {decisionDetail(choice)}
    {decisionDisclosure(choice)}
  </p>{/if}

<style>
  .decisions-note {
    margin: -20px 16px 28px;
    font-size: var(--text-label);
    line-height: 1.5;
    color: var(--color-muted);
  }
</style>
