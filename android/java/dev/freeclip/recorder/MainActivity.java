package dev.freeclip.recorder;

import android.app.NativeActivity;
import android.content.Intent;
import android.media.projection.MediaProjectionManager;
import android.os.Build;

/**
 * The app is still native (NativeActivity runs libfreeclip.so). This subclass
 * exists only to receive the result of the screen-capture permission dialog,
 * which NativeActivity cannot pass on. Both public methods are called from Rust.
 */
public class MainActivity extends NativeActivity {
    private static final int REQUEST_CAPTURE = 4242;

    /** Shows Android's "start recording or casting" dialog. */
    public void requestAppAudioCapture() {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                MediaProjectionManager manager =
                        (MediaProjectionManager) getSystemService(MEDIA_PROJECTION_SERVICE);
                startActivityForResult(manager.createScreenCaptureIntent(), REQUEST_CAPTURE);
            }
        });
    }

    /** Ends the capture service (and with it the screen-capture grant). */
    public void stopAppAudioCapture() {
        stopService(new Intent(this, CaptureService.class));
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQUEST_CAPTURE && resultCode == RESULT_OK && data != null) {
            Intent service = new Intent(this, CaptureService.class);
            service.putExtra("resultCode", resultCode);
            service.putExtra("data", data);
            if (Build.VERSION.SDK_INT >= 26) {
                startForegroundService(service);
            } else {
                startService(service);
            }
        }
    }
}
