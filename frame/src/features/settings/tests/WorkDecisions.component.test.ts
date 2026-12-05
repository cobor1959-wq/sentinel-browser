import "$styles/global.css";
import { expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import type { WorkDecisionPreferenceV1 } from "$shared/ipc/bindings";
import WorkDecisions from "../components/WorkDecisions.svelte";

const native = vi.hoisted(() => ({ read: vi.fn(), set: vi.fn() }));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    workDecisionPreference: native.read,
    workSetDecisionPreference: native.set,
  });
});

const PROFILE = "00000000000000000000000001";
const preference = (choice: WorkDecisionPreferenceV1["choice"]): WorkDecisionPreferenceV1 => ({
  version: 1,
  profile: PROFILE,
  choice,
  effective: choice === "recommended" ? "standard" : choice,
  typesafe_key_present: false,
  error: null,
});

test("offers Standard and Off only, with no TypeSafe key", async () => {
  await page.viewport(1200, 800);
  native.read.mockResolvedValue(preference("standard"));
  native.set.mockResolvedValue(preference("off"));
  const screen = await render(WorkDecisions, { profile: PROFILE });

  await expect.element(screen.getByRole("radio", { name: "Standard" })).toBeChecked();
  await expect.element(screen.getByRole("radio", { name: "Recommended" })).not.toBeInTheDocument();
  await expect.element(screen.getByText("TypeSafe", { exact: false })).not.toBeInTheDocument();
  await expect
    .element(screen.getByText("When this is used, search results and page text go to OpenAI."))
    .toBeVisible();

  await screen.getByText("Off", { exact: true }).click();
  expect(native.set).toHaveBeenCalledWith(PROFILE, "off");
  await expect.element(screen.getByText("Nothing extra is sent.")).toBeVisible();
});

test("an older stored Recommended shows as the Standard that runs", async () => {
  native.read.mockResolvedValue(preference("recommended"));
  const screen = await render(WorkDecisions, { profile: PROFILE });
  await expect.element(screen.getByRole("radio", { name: "Standard" })).toBeChecked();
});
