package app.bigthoughts;

import android.accounts.Account;
import android.accounts.AccountManager;
import android.app.Activity;
import android.content.Intent;
import android.os.Looper;
import com.google.android.gms.auth.api.identity.AuthorizationClient;
import com.google.android.gms.auth.api.identity.AuthorizationRequest;
import com.google.android.gms.auth.api.identity.AuthorizationResult;
import com.google.android.gms.auth.api.identity.Identity;
import com.google.android.gms.common.api.ApiException;
import com.google.android.gms.common.api.Scope;
import java.nio.charset.StandardCharsets;
import java.util.Collections;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;

/** The account picker and consent UI run on the main thread. Only a Rust Drive
 * worker may wait for the result. Background sync must never launch a dialog. */
final class DriveAuthorization {
    private static final int PICK = 6190, CONSENT = 6191;
    private static final String SCOPE = "https://www.googleapis.com/auth/drive";
    private static final String CANCELLED = "Google sign-in canceled";
    private static final String RECONNECT = "Sign in to Google Drive again";
    private final Activity activity;
    // Accessed only on the Android main thread.
    private CompletableFuture<byte[]> pending;

    DriveAuthorization(Activity activity) { this.activity = activity; }

    private static byte[] reply(String token, String error) {
        return new org.json.JSONArray().put(token).put(error).toString().getBytes(StandardCharsets.UTF_8);
    }

    byte[] token(String email) {
        if (Looper.myLooper() == Looper.getMainLooper()) return reply("", "Drive worker required");
        CompletableFuture<byte[]> result = new CompletableFuture<>();
        boolean interactive = email.isEmpty();
        activity.runOnUiThread(() -> {
            if (activity.isDestroyed() || activity.isFinishing() || result.isDone()) {
                result.complete(reply("", CANCELLED));
                return;
            }
            if (!interactive) {
                authorize(new Account(email, "com.google"), result, false);
                return;
            }
            if (pending != null) {
                result.complete(reply("", "Google sign-in already open"));
                return;
            }
            pending = result;
            try {
                Intent picker = AccountManager.newChooseAccountIntent(null, null,
                    new String[]{"com.google"}, null, null, null, null);
                activity.startActivityForResult(picker, PICK);
            } catch (RuntimeException e) {
                result.complete(reply("", "Google account picker unavailable"));
            }
        });
        try {
            return result.get(interactive ? 300 : 30, TimeUnit.SECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return reply("", CANCELLED);
        } catch (java.util.concurrent.TimeoutException | java.util.concurrent.ExecutionException e) {
            return reply("", "Google authorization timed out");
        } finally {
            result.cancel(false);
            if (interactive) activity.runOnUiThread(() -> { if (pending == result) pending = null; });
        }
    }

    private void authorize(Account account, CompletableFuture<byte[]> result, boolean interactive) {
        try {
            AuthorizationRequest request = AuthorizationRequest.builder()
                .setAccount(account)
                .setRequestedScopes(Collections.singletonList(new Scope(SCOPE))).build();
            // Use listeners not tied to onStop: the activity pauses during consent.
            Identity.getAuthorizationClient(activity).authorize(request)
                .addOnSuccessListener(auth -> {
                    if (result.isDone()) return;
                    if (!auth.hasResolution()) {
                        finish(result, auth);
                    } else if (!interactive || pending != result || activity.isDestroyed()) {
                        result.complete(reply("", RECONNECT));
                    } else {
                        try {
                            activity.startIntentSenderForResult(auth.getPendingIntent().getIntentSender(),
                                CONSENT, null, 0, 0, 0);
                        } catch (android.content.IntentSender.SendIntentException | RuntimeException e) {
                            result.complete(reply("", "Cannot open Google consent"));
                        }
                    }
                })
                .addOnCanceledListener(() -> result.complete(reply("", CANCELLED)))
                .addOnFailureListener(e -> result.complete(reply("", failure(e))));
        } catch (RuntimeException e) {
            result.complete(reply("", "Google Play services unavailable"));
        }
    }

    private static String failure(Exception e) {
        return e instanceof ApiException ? "Google authorization failed (" + ((ApiException)e).getStatusCode() + ")"
            : "Google authorization failed";
    }
    private static void finish(CompletableFuture<byte[]> result, AuthorizationResult auth) {
        String token = auth.getAccessToken();
        if (token == null || token.isEmpty() || !auth.getGrantedScopes().contains(SCOPE)) {
            result.complete(reply("", "Google Drive access not granted"));
        } else {
            result.complete(reply(token, ""));
        }
    }
    boolean onResult(int code, int status, Intent data) {
        if (code != PICK && code != CONSENT) return false;
        CompletableFuture<byte[]> result = pending;
        if (result == null || result.isDone()) return true;
        if (status != Activity.RESULT_OK || data == null) {
            result.complete(reply("", CANCELLED));
        } else if (code == PICK) {
            String name = data.getStringExtra(AccountManager.KEY_ACCOUNT_NAME);
            if (name == null || name.isEmpty() || !"com.google".equals(data.getStringExtra(AccountManager.KEY_ACCOUNT_TYPE))) {
                result.complete(reply("", "No Google account selected"));
            } else {
                authorize(new Account(name, "com.google"), result, true);
            }
        } else {
            try {
                AuthorizationClient client = Identity.getAuthorizationClient(activity);
                finish(result, client.getAuthorizationResultFromIntent(data));
            } catch (ApiException | RuntimeException e) {
                result.complete(reply("", failure(e)));
            }
        }
        return true;
    }
    void close() {
        if (pending != null) pending.complete(reply("", CANCELLED));
        pending = null;
    }
}
