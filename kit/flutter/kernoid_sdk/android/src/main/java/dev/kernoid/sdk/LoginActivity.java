// SPDX-License-Identifier: MIT
package dev.kernoid.sdk;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.net.Uri;
import android.os.Bundle;

import java.util.HashSet;
import java.util.Set;

/**
 * Lies, invisible, between the app and the browser's tab with the login. It comes to the front once the login came back
 * – as the result of the tab where the browser can do that (Auth Tab), else through {@link CallbackActivity} – or when
 * the person closed the tab.
 */
public final class LoginActivity extends Activity {
    static final String URL = "url";
    static final String SCHEME = "scheme";
    private static final String STARTED = "started";
    private static final int AUTH_TAB = 1;
    // What androidx.browser calls ACTION_CUSTOM_TABS_CONNECTION and CATEGORY_AUTH_TAB.
    private static final String CUSTOM_TABS = "android.support.customtabs.action.CustomTabsService";
    private static final String AUTH_TAB_CATEGORY = "androidx.browser.auth.category.AuthTab";

    /** Hears how the login window ended. All of this happens on the main thread. */
    interface Listener {
        /** The callback, or null if the person closed the window. */
        void onEnd(String callback);

        void onError(String message);
    }

    private static Listener listener;
    /** What the callback has to come with: the login's scheme and, if it has one, its state. */
    private static String scheme;
    private static String state;
    private static LoginActivity shown;

    private boolean started;

    /** Waits for the callback of the login at `url`. Whoever waited before hears that nothing came. */
    static void await(Listener next, String url, String scheme) {
        cancel();
        listener = next;
        LoginActivity.scheme = scheme;
        Uri page = Uri.parse(url);
        state = page.isHierarchical() ? page.getQueryParameter("state") : null;
    }

    /**
     * Whether somebody waits for this callback. Any app and any page can send one: what does not have the login's own
     * state leaves the login as it is. All of it is checked once more by who gets it.
     */
    static boolean isAwaited(Uri callback) {
        if (listener == null || callback == null || !callback.isHierarchical()) return false;
        if (!scheme.equals(callback.getScheme())) return false;
        if (state == null) return true;
        // Read as the login's own was: getQueryParameters alone leaves a plus as it is.
        return callback.getQueryParameters("state").size() == 1 && state.equals(callback.getQueryParameter("state"));
    }

    static void cancel() {
        end(null);
        if (shown != null) shown.finish();
    }

    /** Ends the login with its callback; false if there is no window to come back to. */
    static boolean comeBack(Uri callback) {
        LoginActivity window = shown;
        end(callback.toString());
        if (window == null || window.isFinishing()) return false;
        // Started from the window itself: in its task, where this closes the tab over it.
        window.startActivity(new Intent(window, LoginActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP));
        return true;
    }

    private static void end(String callback) {
        Listener waiting = listener;
        listener = null;
        if (waiting != null) waiting.onEnd(callback);
    }

    private static void fail(String message) {
        Listener waiting = listener;
        listener = null;
        if (waiting != null) waiting.onError(message);
    }

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        shown = this;
        started = saved != null && saved.getBoolean(STARTED);
    }

    @Override
    protected void onSaveInstanceState(Bundle out) {
        super.onSaveInstanceState(out);
        out.putBoolean(STARTED, started);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        // Back from the browser: whoever waited has the callback already.
        finish();
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        // Without a callback the tab was closed: onResume, which follows, says so.
        if (request != AUTH_TAB || result != RESULT_OK || data == null || data.getData() == null) return;
        end(data.getData().toString());
        finish();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (isFinishing()) return;
        // Android ended the app while the browser was in front: nobody waits any more.
        if (started || listener == null) {
            end(null);
            finish();
            return;
        }
        started = true;
        String url = getIntent().getStringExtra(URL);
        if (url == null) {
            fail("no URL given");
            finish();
            return;
        }
        Uri page = Uri.parse(url);
        Intent browser = new Intent(Intent.ACTION_VIEW, page).addCategory(Intent.CATEGORY_BROWSABLE);
        // Named, so that no other app that opens the server's links gets the login.
        String chosen = browser();
        browser.setPackage(chosen);
        // Asks a browser that can for a tab over the app (Custom Tabs); others open as they are.
        Bundle extras = new Bundle();
        extras.putBinder("android.support.customtabs.extra.SESSION", null);
        browser.putExtras(extras);
        String scheme = getIntent().getStringExtra(SCHEME);
        try {
            if (chosen != null && scheme != null && hasAuthTab(chosen)) {
                // The tab hands the callback to this window alone, not to whichever app declares the scheme. Only asked
                // of a browser that can: another may end the request at once, which looks like a closed tab.
                browser.putExtra("androidx.browser.auth.extra.LAUNCH_AUTH_TAB", true);
                browser.putExtra("androidx.browser.auth.extra.REDIRECT_SCHEME", scheme);
                startActivityForResult(browser, AUTH_TAB);
            } else {
                startActivity(browser);
            }
        } catch (ActivityNotFoundException error) {
            fail("there is no browser");
            finish();
        }
    }

    /** The person's browser; if they chose none, the first browser with tabs over an app; null: Android asks. */
    private String browser() {
        PackageManager packages = getPackageManager();
        // Any page: the server's own may belong to an app.
        Intent any = new Intent(Intent.ACTION_VIEW, Uri.fromParts("https", "", null))
                .addCategory(Intent.CATEGORY_BROWSABLE);
        ResolveInfo own = packages.resolveActivity(any, PackageManager.MATCH_DEFAULT_ONLY);
        if (own == null) return null;
        String name = own.activityInfo.packageName;
        Set<String> browsers = new HashSet<>();
        for (ResolveInfo each : packages.queryIntentActivities(any, PackageManager.MATCH_ALL)) {
            browsers.add(each.activityInfo.packageName);
        }
        if (browsers.contains(name)) return name;
        // What was found is Android's own question which one to take. Any app can say that it has tabs: it has to be a
        // browser, too.
        for (ResolveInfo each : packages.queryIntentServices(new Intent(CUSTOM_TABS), 0)) {
            if (browsers.contains(each.serviceInfo.packageName)) return each.serviceInfo.packageName;
        }
        return null;
    }

    private boolean hasAuthTab(String browser) {
        Intent tabs = new Intent(CUSTOM_TABS).setPackage(browser);
        for (ResolveInfo each : getPackageManager().queryIntentServices(tabs, PackageManager.GET_RESOLVED_FILTER)) {
            if (each.filter != null && each.filter.hasCategory(AUTH_TAB_CATEGORY)) return true;
        }
        return false;
    }

    @Override
    protected void onDestroy() {
        if (shown == this) shown = null;
        super.onDestroy();
    }
}
