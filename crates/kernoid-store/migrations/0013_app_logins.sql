-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Logins of applications that keep their tokens, for their person to see and end (KPR 0023, 1): a name for each that is
-- of no use to log in, unlike the auth request's, and the program it was made with – the browser's, or the device's
-- that asked with a device code. The session it came from may be gone long before.

ALTER TABLE auth_requests ADD COLUMN login_id uuid NOT NULL DEFAULT uuidv7();
ALTER TABLE auth_requests ADD COLUMN user_agent text;
CREATE UNIQUE INDEX auth_requests_login_id ON auth_requests (login_id);

UPDATE auth_requests r SET user_agent = s.user_agent
FROM sessions s WHERE s.id = r.session_id AND r.device_code_hash IS NULL;

-- A new password ends an account's tokens.
CREATE INDEX refresh_tokens_by_account ON refresh_tokens (account_id);
CREATE INDEX access_tokens_by_account ON access_tokens (account_id);

-- When the account was last deactivated: a service account's signed tokens from before that are not good again after it.
ALTER TABLE accounts ADD COLUMN deactivated_at timestamptz;
UPDATE accounts SET deactivated_at = now() WHERE NOT active;

-- Deactivating an account ends its tokens for good; those of accounts deactivated earlier only slept. An account that is
-- only restricted while a request on its data is open keeps its apps' logins; it was deactivated if the last event that
-- says so or takes it back says so.
WITH deactivated AS (
    SELECT a.id FROM accounts a JOIN tenants t ON t.id = a.tenant_id
    WHERE NOT a.active AND (
        SELECT e.event_type FROM events e
        WHERE e.instance_id = t.instance_id AND e.aggregate_type = 'account' AND e.aggregate_id = a.id::text
          AND e.event_type IN ('account.deactivated', 'account.reactivated')
        ORDER BY e.sequence DESC LIMIT 1) = 'account.deactivated'
), renewing AS (
    DELETE FROM refresh_tokens k USING deactivated a WHERE a.id = k.account_id
)
DELETE FROM access_tokens k USING deactivated a WHERE a.id = k.account_id;
-- A restriction ends these, too.
DELETE FROM service_admin_tokens k USING service_secrets s, accounts a
WHERE s.id = k.secret_id AND a.id = s.account_id AND NOT a.active;
DELETE FROM credential_access_tokens k USING accounts a WHERE a.id = k.account_id AND NOT a.active;
DELETE FROM credential_authorizations k USING accounts a WHERE a.id = k.account_id AND NOT a.active;
