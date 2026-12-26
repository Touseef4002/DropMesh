package app.dropmesh;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.view.View;
import android.widget.RadioGroup;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import java.io.*;
import java.nio.file.Files;
import java.util.Arrays;

public final class StreamTest extends Instrumentation {
    private HostActivity host;
    private File directory;
    private byte[] certificate, key;

    @Override public void onCreate(Bundle args) {
        super.onCreate(args);
        start();
    }

    @Override public void onStart() {
        Bundle result = new Bundle();
        try {
            // Leave hosting off so the real native host shuts down as soon as it signals ready.
            runOnMainSync(() -> host = new HostActivity());
            directory = Files.createTempDirectory(getTargetContext().getCacheDir().toPath(), "stream-test").toFile();
            certificate = asset("cert.der");
            key = asset("key.der");
            check(-1, false, true);
            check(3, false, true);
            check(6, false, false);
            check(-1, true, false);
            checkRoles();
            result.putString("streams", "PASS");
            finish(Activity.RESULT_OK, result);
        } catch (Throwable failure) {
            result.putString("failure", android.util.Log.getStackTraceString(failure));
            finish(Activity.RESULT_CANCELED, result);
        } finally {
            if (directory != null) {
                for (File file : directory.listFiles()) file.delete();
                directory.delete();
            }
        }
    }

    private void checkRoles() {
        HostActivity activity = (HostActivity)startActivitySync(new Intent(getTargetContext(), HostActivity.class)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        runOnMainSync(() -> {
            RadioGroup mode = activity.findViewById(R.id.mode);
            for (int id : new int[]{R.id.hostMode, R.id.receiveMode, R.id.sendMode, R.id.hostMode}) {
                mode.check(id);
                if ((activity.findViewById(R.id.credentials).getVisibility() == View.VISIBLE) != (id == R.id.hostMode)
                    || (activity.findViewById(R.id.join).getVisibility() == View.VISIBLE) != (id != R.id.hostMode)
                    || (activity.findViewById(R.id.outgoing).getVisibility() == View.VISIBLE) != (id != R.id.receiveMode))
                    throw new AssertionError("Wrong controls for selected role");
            }
            activity.finish();
        });
    }

    private byte[] asset(String name) throws IOException {
        try (InputStream in = getContext().getAssets().open(name)) {
            byte[] bytes = new byte[in.available()];
            new DataInputStream(in).readFully(bytes);
            return bytes;
        }
    }

    private void check(long size, boolean fail, boolean expectReady) throws Exception {
        ParcelFileDescriptor[] pipe = ParcelFileDescriptor.createReliablePipe();
        try (ParcelFileDescriptor input = pipe[0]; ParcelFileDescriptor output = pipe[1]) {
            host.offerSize = size;
            new FileOutputStream(output.getFileDescriptor()).write(new byte[]{1, 2, 3});
            if (fail) output.closeWithError("Simulated provider failure");
            else output.close();
            try {
                host.runHost("127.0.0.1:0", directory.getPath(), "stream.bin", input, certificate, key);
                if (!expectReady) throw new AssertionError("Accepted damaged source");
            } catch (EOFException error) {
                if (expectReady) throw error;
            }
        }
        if (Arrays.stream(directory.list()).anyMatch(name -> name.startsWith(".tmp"))) {
            throw new AssertionError("Leaked snapshot");
        }
    }
}
