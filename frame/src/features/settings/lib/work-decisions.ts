import * as m from "$shared/i18n/messages";
import type { WorkDecisionChoiceV1 } from "$shared/ipc/bindings";

/** Sentinel doesn't use TypeSafe, so Recommended isn't offered; native runs
 *  a stored Recommended as Standard. */
export const decisionChoices: readonly WorkDecisionChoiceV1[] = ["standard", "off"];

const LABELS: Record<WorkDecisionChoiceV1, () => string> = {
  recommended: m.settings_decisions_standard,
  standard: m.settings_decisions_standard,
  off: m.settings_decisions_off,
};

const DETAILS: Record<WorkDecisionChoiceV1, () => string> = {
  recommended: m.settings_decisions_standard_help,
  standard: m.settings_decisions_standard_help,
  off: m.settings_decisions_off_help,
};

export const decisionLabel = (choice: WorkDecisionChoiceV1) => LABELS[choice]();
export const decisionDetail = (choice: WorkDecisionChoiceV1) => DETAILS[choice]();

/** Names where page text goes under what actually runs. */
export function decisionDisclosure(choice: WorkDecisionChoiceV1): string {
  return choice === "off"
    ? m.settings_decisions_disclosure_off()
    : m.settings_decisions_disclosure_openai();
}
