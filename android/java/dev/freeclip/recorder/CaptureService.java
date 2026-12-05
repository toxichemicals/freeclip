package dev.freeclip.recorder;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioPlaybackCaptureConfiguration;
import android.media.AudioRecord;
import android.media.projection.MediaProjection;
import android.media.projection.MediaProjectionManager;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.util.Log;

/**
 * Foreground service that captures the audio other apps play (Android 10+) and
 * hands it to the Rust side as 48 kHz stereo 16-bit samples.
 */
public class CaptureService extends Service {
    static {
        // Registers libfreeclip.so for the native methods below.
        System.loadLibrary("freeclip");
    }

    private static final String TAG = "freeclip";
    private static final int RATE = 48000;

    /** Receives interleaved stereo samples. */
    private static native void nativePush(short[] samples, int count);

    /** Tells Rust whether capture is running. */
    private static native void nativeState(boolean running);

    private MediaProjection projection;
    private MediaProjection.Callback projectionCallback;
    private AudioRecord record;
    private Thread thread;
    private volatile boolean stopping;

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent == null || record != null) {
            return START_NOT_STICKY;
        }
        try {
            startInForeground();
            begin(intent);
        } catch (Throwable t) {
            Log.e(TAG, "app audio capture failed", t);
            stopSelf();
        }
        return START_NOT_STICKY;
    }

    private void startInForeground() {
        Notification.Builder builder;
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationManager manager = getSystemService(NotificationManager.class);
            manager.createNotificationChannel(new NotificationChannel(
                    "capture", "Audio capture", NotificationManager.IMPORTANCE_LOW));
            builder = new Notification.Builder(this, "capture");
        } else {
            builder = new Notification.Builder(this);
        }
        Notification notification = builder
                .setContentTitle("freeclip")
                .setContentText("Capturing audio from other apps")
                .setSmallIcon(android.R.drawable.ic_btn_speak_now)
                .setOngoing(true)
                .build();
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(1, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION);
        } else {
            startForeground(1, notification);
        }
    }

    private void begin(Intent intent) {
        MediaProjectionManager manager =
                (MediaProjectionManager) getSystemService(MEDIA_PROJECTION_SERVICE);
        Intent data = intent.getParcelableExtra("data");
        projection = manager.getMediaProjection(intent.getIntExtra("resultCode", 0), data);
        projectionCallback = new MediaProjection.Callback() {
            @Override
            public void onStop() {
                stopSelf();
            }
        };
        projection.registerCallback(projectionCallback, new Handler(Looper.getMainLooper()));

        AudioPlaybackCaptureConfiguration config =
                new AudioPlaybackCaptureConfiguration.Builder(projection)
                        .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                        .addMatchingUsage(AudioAttributes.USAGE_GAME)
                        .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                        .build();
        AudioFormat format = new AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(RATE)
                .setChannelMask(AudioFormat.CHANNEL_IN_STEREO)
                .build();
        int minimum = AudioRecord.getMinBufferSize(
                RATE, AudioFormat.CHANNEL_IN_STEREO, AudioFormat.ENCODING_PCM_16BIT);
        record = new AudioRecord.Builder()
                .setAudioFormat(format)
                .setAudioPlaybackCaptureConfig(config)
                .setBufferSizeInBytes(Math.max(minimum, RATE / 5 * 4) * 2)
                .build();
        record.startRecording();

        thread = new Thread(new Runnable() {
            @Override
            public void run() {
                short[] buffer = new short[RATE / 10 * 2]; // 100 ms
                while (!stopping) {
                    int count = record.read(buffer, 0, buffer.length);
                    if (count > 0) {
                        nativePush(buffer, count);
                    } else if (count < 0) {
                        break;
                    }
                }
            }
        }, "freeclip-capture");
        thread.start();
        nativeState(true);
    }

    @Override
    public void onDestroy() {
        nativeState(false);
        stopping = true;
        try {
            if (record != null) {
                record.stop();
            }
            if (thread != null) {
                thread.join(500);
            }
        } catch (Throwable t) {
            Log.w(TAG, "stopping capture", t);
        }
        if (record != null) {
            record.release();
            record = null;
        }
        if (projection != null) {
            if (projectionCallback != null) {
                projection.unregisterCallback(projectionCallback);
            }
            projection.stop();
            projection = null;
        }
        super.onDestroy();
    }
}
