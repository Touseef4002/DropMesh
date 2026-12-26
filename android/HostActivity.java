package app.dropmesh;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.net.*;
import android.net.wifi.WifiManager;
import android.os.*;
import android.provider.OpenableColumns;
import android.view.View;
import android.view.WindowManager;
import android.widget.*;
import com.google.zxing.BarcodeFormat;
import com.google.zxing.common.BitMatrix;
import com.google.zxing.qrcode.QRCodeWriter;
import java.io.*;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.security.*;
import java.security.cert.X509Certificate;
import java.util.*;
import java.util.concurrent.CompletableFuture;

public final class HostActivity extends Activity {
    static { System.loadLibrary("dropmesh"); }

    native void runHost(String address, String directory, String name,
                                ParcelFileDescriptor source, byte[] certificate, byte[] key) throws IOException;
    private native void stopHost();
    private native String nearby(String local);
    private native void runPeer(String endpoint, String directory, String token, String name,
                                ParcelFileDescriptor source) throws IOException;
    private RadioGroup mode;
    private EditText endpoint, token;
    private boolean searching;

    private static final int IDENTITY = 1, OFFER = 2, EXPORT = 3, LAN = 4, SEARCH = 5;
    private static final String ACCESS = Manifest.permission.ACCESS_LOCAL_NETWORK;
    private TextView status, invite;
    private EditText address, password;
    private ImageView qr;
    private Uri identity, offer;
    private String fileName;
    long offerSize = -1;
    private File received;
    private WifiManager.MulticastLock multicast;
    private volatile boolean hosting;
    private boolean exporting;
    private AlertDialog dialog;

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        setContentView(R.layout.host);
        status = findViewById(R.id.status);
        invite = findViewById(R.id.invite);
        address = findViewById(R.id.address);
        password = findViewById(R.id.password);
        qr = findViewById(R.id.qr);
        received = new File(getNoBackupFilesDir(), "received.bin");
        address.setText(localAddress());
        mode = findViewById(R.id.mode);
        endpoint = findViewById(R.id.endpoint);
        token = findViewById(R.id.token);
        findViewById(R.id.search).setOnClickListener(v -> search());
        mode.setOnCheckedChangeListener((group, id) -> {
            boolean host = id == R.id.hostMode;
            findViewById(R.id.credentials).setVisibility(host ? View.VISIBLE : View.GONE);
            findViewById(R.id.join).setVisibility(host ? View.GONE : View.VISIBLE);
            findViewById(R.id.outgoing).setVisibility(id == R.id.receiveMode ? View.GONE : View.VISIBLE);
            ((Button)findViewById(R.id.start)).setText(host ? "Start session" : "Join session");
            if (host) token.setText("");
            status.setText(host ? "Share over local Wi-Fi." : "Find a host or enter its address and port.");
        });
        findViewById(R.id.identity).setOnClickListener(v -> pick(IDENTITY));
        findViewById(R.id.offer).setOnClickListener(v -> pick(OFFER));
        findViewById(R.id.start).setOnClickListener(v -> start());
        findViewById(R.id.stop).setOnClickListener(v -> stop());
        findViewById(R.id.save).setOnClickListener(v -> startActivityForResult(
            new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                .setType("application/octet-stream").putExtra(Intent.EXTRA_TITLE, "dropmesh.bin"), EXPORT));
        findViewById(R.id.reconnect).setOnClickListener(v -> {
            findViewById(R.id.setup).setVisibility(View.VISIBLE);
            status.setText("Start a session and ask the sender to select the original file within 24 hours. The private copy stays here.");
        });
        findViewById(R.id.discard).setOnClickListener(v -> new AlertDialog.Builder(this)
            .setTitle("Discard the verified copy?").setMessage("This removes the private file from DropMesh.")
            .setNegativeButton("Keep", null).setPositiveButton("Discard", (d, w) ->
                idle(received.delete() ? "Private copy removed." : "Could not remove the private copy.")).show());
        idle(received.exists() ? "An upload is ready to save." : "Share over local Wi-Fi. Keep this screen open while sharing.");
    }

    private String localAddress() {
        ConnectivityManager manager = getSystemService(ConnectivityManager.class);
        for (Network network : manager.getAllNetworks()) {
            NetworkCapabilities caps = manager.getNetworkCapabilities(network);
            LinkProperties links = manager.getLinkProperties(network);
            if (caps == null || links == null || !(caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)
                    || caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET))) continue;
            for (LinkAddress link : links.getLinkAddresses()) {
                InetAddress ip = link.getAddress();
                if (ip instanceof Inet4Address && ip.isSiteLocalAddress()) return ip.getHostAddress();
            }
        }
        return "";
    }

    private void idle(String message) {
        hosting = false;
        getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON | WindowManager.LayoutParams.FLAG_SECURE);
        if (dialog != null) dialog.dismiss();
        hideInvite();
        boolean pending = received.exists();
        findViewById(R.id.session).setVisibility(View.GONE);
        findViewById(R.id.setup).setVisibility(pending || exporting ? View.GONE : View.VISIBLE);
        findViewById(R.id.export).setVisibility(pending && !exporting ? View.VISIBLE : View.GONE);
        status.setText(message);
    }

    private void pick(int request) {
        startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
            .setType("*/*").putExtra(Intent.EXTRA_LOCAL_ONLY, true), request);
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (result != RESULT_OK || data == null) return;
        Uri uri = data.getData();
        if (uri == null || !"content".equals(uri.getScheme())) {
            status.setText("Choose a file from a local document provider.");
            return;
        }
        if (request == EXPORT) {
            exporting = true;
            idle("Copying and verifying your file…");
            new Thread(() -> export(uri)).start();
            return;
        }
        try (Cursor cursor = getContentResolver().query(uri, null, null, null, null)) {
            boolean row = cursor != null && cursor.moveToFirst();
            int label = row ? cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME) : -1;
            String name = label < 0 ? null : cursor.getString(label);
            if (request == IDENTITY) {
                identity = uri;
                ((Button)findViewById(R.id.identity)).setText(name == null ? "Certificate selected" : name);
            } else if (request == OFFER) {
                int size = row ? cursor.getColumnIndex(OpenableColumns.SIZE) : -1;
                offerSize = size < 0 || cursor.isNull(size) ? -1 : cursor.getLong(size);
                offer = uri;
                fileName = name == null ? "offer.bin" : name;
                ((Button)findViewById(R.id.offer)).setText(fileName);
            }
        } catch (RuntimeException e) {
            status.setText("Cannot access the selected document. Choose it again.");
        }
    }

    @Override public void onRequestPermissionsResult(int request, String[] permissions, int[] grants) {
        super.onRequestPermissionsResult(request, permissions, grants);
        if (request != LAN && request != SEARCH) return;
        if (grants.length > 0 && grants[0] == PackageManager.PERMISSION_GRANTED) {
            if (request == SEARCH) search(); else start();
        }
        else status.setText("Local network access is required. Allow Nearby devices in Settings, then retry.");
    }

    private boolean permitted(int request) {
        if (Build.VERSION.SDK_INT < 37 || checkSelfPermission(ACCESS) == PackageManager.PERMISSION_GRANTED) return true;
        requestPermissions(new String[]{ACCESS}, request);
        return false;
    }

    private void search() {
        if (searching || !permitted(SEARCH)) return;
        String local = address.getText().toString();
        searching = true;
        findViewById(R.id.search).setEnabled(false);
        findViewById(R.id.start).setEnabled(false);
        status.setText("Looking for nearby hosts…");
        listenForMulticast();
        new Thread(() -> {
            String result = nearby(local);
            runOnUiThread(() -> {
                searching = false;
                releaseMulticast();
                if (isDestroyed()) return;
                findViewById(R.id.search).setEnabled(true);
                findViewById(R.id.start).setEnabled(true);
                if (mode.getCheckedRadioButtonId() == R.id.hostMode || !hasWindowFocus()) return;
                if (result == null || result.isEmpty()) {
                    status.setText("No hosts found. Enter the address and port manually.");
                    return;
                }
                String[] hosts = result.split("\\n");
                status.setText("Check the address against the host screen.");
                dialog = new AlertDialog.Builder(this).setTitle("Nearby hosts")
                    .setItems(hosts, (d, i) -> endpoint.setText(hosts[i])).setNegativeButton("Cancel", null).show();
            });
        }).start();
    }

    private void begin() {
        hosting = true;
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON | WindowManager.LayoutParams.FLAG_SECURE);
        findViewById(R.id.setup).setVisibility(View.GONE);
        findViewById(R.id.export).setVisibility(View.GONE);
        findViewById(R.id.session).setVisibility(View.VISIBLE);
        hideInvite();
    }

    private void join(boolean send) {
        String remote = endpoint.getText().toString();
        String invitation = token.getText().toString();
        if (!remote.matches("[0-9.]+:[0-9]{1,5}") || !invitation.matches("[0-9a-fA-F]{32}")) {
            status.setText("Enter the host IP, port and 32-character invitation.");
            return;
        }
        if (send && (offer == null || offer.equals(identity) || offerSize > 1024L * 1024 * 1024)) {
            status.setText("Choose a file up to 1 GiB. Keep your certificate private.");
            return;
        }
        token.setText("");
        begin();
        status.setText(send ? "Preparing a private copy…" : "Connecting to the host…");
        new Thread(() -> {
            String message = send ? "The host confirmed the verified save." : "Received and verified. Save a copy to a folder.";
            try (ParcelFileDescriptor source = send ? getContentResolver().openFileDescriptor(offer, "r") : null) {
                if (send && source == null) throw new IOException();
                if (hosting) runPeer(remote, received.getParent(), invitation, fileName, source);
            } catch (Exception error) {
                message = "Could not complete the transfer. Check the host, invitation, approvals and available storage.";
            }
            String result = message;
            runOnUiThread(() -> {
                if (!isDestroyed()) idle(hosting ? result : "Session stopped.");
            });
        }).start();
    }

    private void start() {
        if (searching || !permitted(LAN)) return;
        int role = mode.getCheckedRadioButtonId();
        if (role != R.id.hostMode) {
            join(role == R.id.sendMode);
            return;
        }
        String ip = address.getText().toString();
        if (identity == null || offer == null || offer.equals(identity) || password.length() == 0 || ip.isEmpty()) {
            status.setText("Enter your local address, select a certificate and file, and enter the certificate password.");
            return;
        }
        if (offerSize > 1024L * 1024 * 1024) {
            status.setText("Choose a file up to 1 GiB.");
            return;
        }
        if (offerSize > getNoBackupFilesDir().getUsableSpace()) {
            status.setText("Free space for a temporary copy of " + offerSize + " bytes, then retry.");
            return;
        }
        char[] pass = new char[password.length()];
        password.getText().getChars(0, pass.length, pass, 0);
        password.setText("");
        begin();
        status.setText(offerSize < 0 ? "Size unknown. Preparing a temporary copy up to 1 GiB…"
            : "Checking certificate and preparing the file…");
        new Thread(() -> host(ip, pass)).start();
    }

    private void host(String ip, char[] pass) {
        String message = "Sharing ended.";
        byte[] key = null;
        try {
            KeyStore store = KeyStore.getInstance("PKCS12");
            try (InputStream input = getContentResolver().openInputStream(identity)) {
                if (input == null) throw new IOException();
                store.load(input, pass);
            }
            String alias = null;
            for (String entry : Collections.list(store.aliases())) {
                if (store.isKeyEntry(entry)) {
                    if (alias != null) throw new KeyStoreException();
                    alias = entry;
                }
            }
            if (alias == null) throw new KeyStoreException();
            X509Certificate cert = (X509Certificate) store.getCertificate(alias);
            cert.checkValidity();
            if (cert.getBasicConstraints() >= 0 || cert.getSubjectAlternativeNames() == null ||
                    cert.getSubjectAlternativeNames().stream().noneMatch(s -> Integer.valueOf(7).equals(s.get(0)) && ip.equals(s.get(1)))) {
                throw new GeneralSecurityException();
            }
            key = store.getKey(alias, pass).getEncoded();
            if (key == null) throw new GeneralSecurityException();
            try (ParcelFileDescriptor source = getContentResolver().openFileDescriptor(offer, "r")) {
                if (source == null) throw new IOException();
                if (hosting) runHost(ip + ":8443", received.getParent(), fileName, source, cert.getEncoded(), key);
            }
        } catch (Exception e) {
            message = key != null && e instanceof EOFException ? "The document stream failed or changed. Save a local copy and select it again."
                : key == null ? "Check the .p12 password, expiry and matching IP address."
                : "Cannot host. Check the address, port 8443, file access, 1 GiB limit and free space.";
        } finally {
            Arrays.fill(pass, '\0');
            if (key != null) Arrays.fill(key, (byte)0);
            String result = message;
            runOnUiThread(() -> {
                if (!isDestroyed()) idle(received.exists() && result.equals("Sharing ended.") ? "Sharing ended. Save the verified upload." : result);
            });
        }
    }

    // A reliable Android pipe can report a producer error separately from EOF on its data descriptor.
    private void verifySource(ParcelFileDescriptor source, long bytes) throws EOFException {
        try {
            source.checkError();
        } catch (IOException error) {
            throw new EOFException("Document provider failed while streaming");
        }
        if (offerSize >= 0 && bytes != offerSize) throw new EOFException("Document size changed");
    }

    // Called from Rust worker threads. Only the approval waits for a user decision.
    public boolean onHostEvent(String kind, String detail) {
        if (!hosting) return false;
        if ("approve".equals(kind)) {
            // A disconnect can dismiss a pending request before the user responds.
            CompletableFuture<Boolean> answer = new CompletableFuture<>();
            runOnUiThread(() -> {
                if (!hosting || (dialog != null && dialog.isShowing())) {
                    answer.complete(false);
                    return;
                }
                hideInvite();
                boolean fingerprint = detail.startsWith("Match host fingerprint ");
                dialog = new AlertDialog.Builder(this).setTitle(fingerprint ? "Compare every group on the host" : "Approval required")
                    .setMessage(detail).setCancelable(false)
                    .setNegativeButton("Decline", (d, w) -> answer.complete(false))
                    .setPositiveButton("Approve", (d, w) -> answer.complete(true))
                    .setOnDismissListener(d -> answer.complete(false)).show();
            });
            boolean accepted = answer.join();
            runOnUiThread(() -> {
                if (!hosting) return;
                status.setText(accepted ? "Approved. Keep DropMesh open while transferring."
                    : "Request declined. Restart sharing for a new invitation.");
            });
            return hosting && accepted;
        }
        runOnUiThread(() -> {
            if (!hosting) return;
            if ("ready".equals(kind)) showInvite(detail);
            if ("fingerprint".equals(kind)) ((TextView)findViewById(R.id.fingerprint)).setText("Host fingerprint\n" + detail);
            if ("connecting".equals(kind)) status.setText("Connecting to the host…");
            if ("pairing".equals(kind)) status.setText("Approve on the host only if the codes match.\n" + detail);
            if ("paired".equals(kind)) status.setText("Connected. Waiting for the offer and approval.");
            if ("progress".equals(kind)) status.setText(detail);
            if ("saved".equals(kind)) status.setText("Upload verified. Stop sharing to save it to a folder.");
        });
        return hosting;
    }

    private void listenForMulticast() {
        WifiManager wifi = getApplicationContext().getSystemService(WifiManager.class);
        if (wifi == null) return;
        try {
            multicast = wifi.createMulticastLock("DropMesh");
            multicast.acquire();
        } catch (SecurityException ignored) {
            // Manual pairing still works when multicast is restricted.
            multicast = null;
        }
    }

    private void showInvite(String url) {
        listenForMulticast();
        status.setText("Scan within two minutes. Confirm the matching six digits on both devices.");
        invite.setText(url.replace("/#", "\n"));
        invite.setVisibility(View.VISIBLE);
        try {
            BitMatrix code = new QRCodeWriter().encode(url, BarcodeFormat.QR_CODE, 480, 480);
            int[] pixels = new int[480 * 480];
            for (int i = 0; i < pixels.length; i++) pixels[i] = code.get(i % 480, i / 480) ? 0xff102c3a : 0xffffffff;
            qr.setImageBitmap(Bitmap.createBitmap(pixels, 480, 480, Bitmap.Config.ARGB_8888));
            qr.setVisibility(View.VISIBLE);
        } catch (com.google.zxing.WriterException e) {
            status.setText("Open the address and enter the invitation within two minutes.");
        }
        invite.postDelayed(() -> {
            if (hosting && invite.getText().toString().equals(url.replace("/#", "\n"))) {
                hideInvite();
                status.setText("Invitation expired. Stop sharing and start again.");
            }
        }, 120000);
    }

    private void releaseMulticast() {
        if (multicast != null) {
            multicast.release();
            multicast = null;
        }
    }

    private void hideInvite() {
        releaseMulticast();
        ((TextView)findViewById(R.id.fingerprint)).setText("");
        qr.setImageDrawable(null);
        qr.setVisibility(View.GONE);
        invite.setText("");
        invite.setVisibility(View.GONE);
    }

    private void stop() {
        hosting = false;
        hideInvite();
        if (dialog != null) dialog.dismiss();
        stopHost();
        status.setText("Stopping…");
    }

    @Override protected void onStop() {
        if (hosting) stop();
        if (searching) releaseMulticast();
        super.onStop();
    }

    private void export(Uri uri) {
        String outcome;
        try {
            MessageDigest digest = MessageDigest.getInstance("SHA-256");
            byte[] buffer = new byte[65536];
            try (InputStream in = new FileInputStream(received);
                 OutputStream out = getContentResolver().openOutputStream(uri, "w")) {
                if (out == null) throw new IOException();
                for (int n; (n = in.read(buffer)) != -1; ) {
                    digest.update(buffer, 0, n);
                    out.write(buffer, 0, n);
                }
            }
            byte[] expected = digest.digest();
            try (InputStream in = getContentResolver().openInputStream(uri)) {
                if (in == null) throw new IOException();
                for (int n; (n = in.read(buffer)) != -1; ) digest.update(buffer, 0, n);
            }
            if (!MessageDigest.isEqual(expected, digest.digest())) throw new IOException();
            outcome = received.delete() ? "Saved and verified." : "Saved and verified. Private copy retained.";
        } catch (Exception e) {
            outcome = "Could not verify the export. Check the destination for a partial file. Your private copy is safe.";
        }
        String result = outcome;
        runOnUiThread(() -> {
            exporting = false;
            if (!isDestroyed()) idle(result);
        });
    }
}
