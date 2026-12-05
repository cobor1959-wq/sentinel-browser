import "$styles/global.css";
import { expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import { PROFILE, models } from "$shared/testing/work-models";
import AiPage from "../components/sections/AiPage.svelte";

vi.mock("$domain/tabs", () => ({
  tabs: { profile: () => ({ id: "00000000000000000000000001", kind: "regular" }) },
}));
const native = vi.hoisted(() => ({ read: vi.fn(), set: vi.fn() }));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    workModels: native.read,
    settingSet: native.set,
    workLocalServers: async () => [],
    workDecisionPreference: async () => ({
      version: 1,
      profile: PROFILE,
      choice: "standard",
      effective: "standard",
      typesafe_key_present: false,
      error: null,
    }),
  });
});

test("Local only is on by default and offers only the local server", async () => {
  await page.viewport(1100, 1200);
  native.read.mockResolvedValue(models({ keys: { anthropic: "set" } }));
  const screen = await render(AiPage);
  await expect.element(screen.getByRole("switch", { name: "Local only" })).toBeChecked();
  await expect
    .element(screen.getByRole("heading", { name: "Local or custom server" }))
    .toBeVisible();
  expect(screen.getByRole("heading", { name: "Anthropic" }).query()).toBeNull();
  await expect
    .element(screen.getByText("Turn off Local only to add cloud providers", { exact: false }))
    .toBeVisible();
});
