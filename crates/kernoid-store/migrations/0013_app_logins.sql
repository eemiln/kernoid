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

-- Deactivating an account ends its tokens for good; those of accounts deactivated earlier only slept.
DELETE FROM refresh_tokens k USING accounts a WHERE a.id = k.account_id AND NOT a.active;
DELETE FROM access_tokens k USING accounts a WHERE a.id = k.account_id AND NOT a.active;
DELETE FROM service_admin_tokens k USING service_secrets s, accounts a
WHERE s.id = k.secret_id AND a.id = s.account_id AND NOT a.active;
DELETE FROM credential_access_tokens k USING accounts a WHERE a.id = k.account_id AND NOT a.active;
DELETE FROM credential_authorizations k USING accounts a WHERE a.id = k.account_id AND NOT a.active;
