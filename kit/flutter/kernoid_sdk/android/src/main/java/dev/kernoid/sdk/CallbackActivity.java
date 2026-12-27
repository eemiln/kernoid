// SPDX-License-Identifier: MIT
package dev.kernoid.sdk;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;

/**
 * Where the browser comes back: hands the callback to whoever waits for the login, and brings the app back over the
 * browser's tab. The browser may have opened this in a task of its own: nothing here relies on being in the app's.
 */
public final class CallbackActivity extends Activity {
    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        Uri callback = getIntent().getData();
        if (callback != null && LoginActivity.isWaiting() && !LoginActivity.comeBack(callback)) {
            // Android let go of the window under the browser's tab, not of the app.
            Intent app = getPackageManager().getLaunchIntentForPackage(getPackageName());
            if (app != null) startActivity(app);
        }
        finish();
    }
}
