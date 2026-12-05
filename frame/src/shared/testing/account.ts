import type { AccountV1 } from "$shared/ipc/bindings";

/** A signed-out account on Sentinel's server, as `account_get` answers it. */
export function accountFixture(overrides: Partial<AccountV1> = {}): AccountV1 {
  return {
    version: 1,
    available: true,
    server: "https://api.zephium.app",
    custom_server: false,
    hosted_models: true,
    billing: true,
    signup_open: true,
    update_required: false,
    signed_in: false,
    vault_fault: false,
    pending_email: null,
    resend_in: null,
    email: null,
    name: null,
    avatar: null,
    plan: null,
    usage: null,
    subscription: null,
    offers: [],
    checkout_open: false,
    portal_open: false,
    signup_mode: null,
    billing_review: false,
    plan_change: null,
    notice: null,
    unsettled: [],
    ...overrides,
  };
}
