package com.mx5ic.enhancer;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.media.projection.MediaProjectionManager;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.view.View;
import android.widget.Button;
import android.widget.SeekBar;
import android.widget.TextView;
import android.widget.Toast;

public class MainActivity extends Activity implements View.OnClickListener, SeekBar.OnSeekBarChangeListener {
    private static final int REQUEST_MEDIA_PROJECTION = 1001;

    private Button btnToggleStream;
    private TextView textStatus;
    private TextView textAncTelemetry;
    private TextView textSnrTelemetry;
    private TextView badgeAiActive;
    private TextView textAiGenre;
    private TextView textAiDecision;
    private TextView textAiReasoningDetail;
    private Button btnToggleAutonomous;
    private Button btnToggleManual;
    private View layoutManualControls;

    private TextView labelAncDepth;
    private TextView labelSpatial;
    private TextView labelCrossfeed;
    private TextView labelBass;
    private TextView labelDialogue;
    private SeekBar seekAncDepth;
    private SeekBar seekSpatial;
    private SeekBar seekCrossfeed;
    private SeekBar seekBass;
    private SeekBar seekDialogue;
    private Button btnProfile;
    private Button btnToggleNoiseCancellation;
    private Button btnToggleDeHum;
    private TextView textAiSuiteHeader;
    private TextView textAiSuiteDetails;

    private boolean isEnhancerActive = false;
    private boolean isAutonomousActive = true;
    private int currentAncMode = 2; // 0=Off, 1=Light, 2=Adaptive, 3=Deep Studio
    private boolean isDeHumForced = false;
    private int currentProfileIdx = 0;

    private final String[] profileNames = {
        "Mode: Cinema 3D Surround",
        "Mode: Concert Hall Live 3D",
        "Mode: Vocal Intimacy & Center",
        "Mode: Club Bass Reflex",
        "Mode: Night Audiophile & ANC",
        "Mode: Studio Reference Flat",
        "Mode: Harman Target (Consumer)"
    };

    private final String[] ancModeLabels = {
        "ANC: OFF",
        "ANC: Light (-12 dB)",
        "ANC: Adaptive (-22 dB)",
        "ANC: Deep Studio (-32 dB)"
    };

    private MediaProjectionManager projectionManager;
    private final android.os.Handler uiHandler = new android.os.Handler(android.os.Looper.getMainLooper());
    private final Runnable statusUpdater = new StatusUpdateRunner(this);

    private static class GlobalCrashLogger implements Thread.UncaughtExceptionHandler {
        private final Thread.UncaughtExceptionHandler defaultHandler = Thread.getDefaultUncaughtExceptionHandler();

        @Override
        public void uncaughtException(Thread t, Throwable e) {
            Log.e("Mx5icCrash", "FATAL UNCAUGHT EXCEPTION in thread " + t.getName() + ": " + e.getMessage(), e);
            if (defaultHandler != null) defaultHandler.uncaughtException(t, e);
        }
    }

    private static class StatusUpdateRunner implements Runnable {
        private final java.lang.ref.WeakReference<MainActivity> activityRef;
        public StatusUpdateRunner(MainActivity activity) {
            this.activityRef = new java.lang.ref.WeakReference<>(activity);
        }
        @Override
        public void run() {
            MainActivity act = activityRef.get();
            if (act != null && act.isEnhancerActive) {
                act.refreshAiDecisions();
                act.uiHandler.postDelayed(this, 400);
            }
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        Thread.setDefaultUncaughtExceptionHandler(new GlobalCrashLogger());
        setContentView(R.layout.activity_main);

        btnToggleStream = findViewById(R.id.btnToggleStream);
        textStatus = findViewById(R.id.textStatus);
        textAncTelemetry = findViewById(R.id.textAncTelemetry);
        textSnrTelemetry = findViewById(R.id.textSnrTelemetry);
        badgeAiActive = findViewById(R.id.badgeAiActive);
        textAiGenre = findViewById(R.id.textAiGenre);
        textAiDecision = findViewById(R.id.textAiDecision);
        textAiReasoningDetail = findViewById(R.id.textAiReasoningDetail);
        btnToggleAutonomous = findViewById(R.id.btnToggleAutonomous);
        btnToggleManual = findViewById(R.id.btnToggleManual);
        layoutManualControls = findViewById(R.id.layoutManualControls);

        labelAncDepth = findViewById(R.id.labelAncDepth);
        labelSpatial = findViewById(R.id.labelSpatial);
        labelCrossfeed = findViewById(R.id.labelCrossfeed);
        labelBass = findViewById(R.id.labelBass);
        labelDialogue = findViewById(R.id.labelDialogue);
        seekAncDepth = findViewById(R.id.seekAncDepth);
        seekSpatial = findViewById(R.id.seekSpatial);
        seekCrossfeed = findViewById(R.id.seekCrossfeed);
        seekBass = findViewById(R.id.seekBass);
        seekDialogue = findViewById(R.id.seekDialogue);
        btnProfile = findViewById(R.id.btnProfile);
        btnToggleNoiseCancellation = findViewById(R.id.btnToggleNoiseCancellation);
        btnToggleDeHum = findViewById(R.id.btnToggleDeHum);
        textAiSuiteHeader = findViewById(R.id.textAiSuiteHeader);
        textAiSuiteDetails = findViewById(R.id.textAiSuiteDetails);

        projectionManager = (MediaProjectionManager) getSystemService(Context.MEDIA_PROJECTION_SERVICE);
        btnToggleStream.setOnClickListener(this);
        btnToggleAutonomous.setOnClickListener(this);
        btnToggleManual.setOnClickListener(this);
        btnProfile.setOnClickListener(this);
        btnToggleNoiseCancellation.setOnClickListener(this);
        btnToggleDeHum.setOnClickListener(this);

        seekAncDepth.setOnSeekBarChangeListener(this);
        seekSpatial.setOnSeekBarChangeListener(this);
        seekCrossfeed.setOnSeekBarChangeListener(this);
        seekBass.setOnSeekBarChangeListener(this);
        seekDialogue.setOnSeekBarChangeListener(this);

        java.util.List<String> perms = new java.util.ArrayList<>();
        if (checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            perms.add(android.Manifest.permission.RECORD_AUDIO);
        }
        if (Build.VERSION.SDK_INT >= 33 &&
                checkSelfPermission("android.permission.POST_NOTIFICATIONS") != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            perms.add("android.permission.POST_NOTIFICATIONS");
        }
        if (!perms.isEmpty()) {
            requestPermissions(perms.toArray(new String[0]), 1002);
        }

        updateModelSuiteStatus();
    }

    private void updateModelSuiteStatus() {
        try {
            String[] assets = getAssets().list("models");
            int count = assets != null ? assets.length : 8;
            textAiSuiteHeader.setText("0.58B Conformer + Neural Reasoning Suite");
            textAiSuiteDetails.setText(count + " Neural Models On-Device (Zero Cloud | Spectral ANC)");
        } catch (Exception ignored) {}
    }

    public void refreshAiDecisions() {
        try {
            OnDeviceAudioEngine engine = AudioCaptureService.getAudioEngine();
            if (engine != null) {
                textAncTelemetry.setText(String.format("ANC: -%.1f dB", engine.getLiveAncReductionDb()));
                textSnrTelemetry.setText(String.format("SNR: %.1f dB", engine.getLiveSnrDb()));
                if (engine.getInputRms() > 0.0008f) {
                    textAiGenre.setText(engine.getAiSceneText());
                    textAiDecision.setText(engine.getAiDecisionText());
                    textAiReasoningDetail.setText(engine.getAiStageText());
                } else {
                    textAiGenre.setText("Scene: Silence Squelch Guard Active");
                    textAiDecision.setText("Noise: Digital silence (-inf dBFS) zero-leakage");
                }
            }
        } catch (Throwable ignored) {}
    }

    @Override
    public void onClick(View v) {
        OnDeviceAudioEngine engine = AudioCaptureService.getAudioEngine();
        if (v == btnProfile) {
            cycleHardwareProfile();
            return;
        } else if (v == btnToggleNoiseCancellation) {
            currentAncMode = (currentAncMode + 1) % 4;
            if (engine != null) engine.setAncMode(currentAncMode);
            btnToggleNoiseCancellation.setText(ancModeLabels[currentAncMode]);
            btnToggleNoiseCancellation.setBackgroundResource(
                currentAncMode == 0 ? R.drawable.bg_pill_slate : R.drawable.bg_pill_emerald
            );
            int depth = currentAncMode == 0 ? 0 : (currentAncMode == 1 ? 12 : (currentAncMode == 2 ? 22 : 32));
            seekAncDepth.setProgress(depth);
            labelAncDepth.setText("Spectral ANC Suppression: -" + depth + " dB");
            return;
        } else if (v == btnToggleDeHum) {
            isDeHumForced = !isDeHumForced;
            if (engine != null) engine.setDeHumEnabled(isDeHumForced);
            btnToggleDeHum.setText(isDeHumForced ? "De-Hum: FORCED ON" : "De-Hum: AUTO");
            btnToggleDeHum.setBackgroundResource(
                isDeHumForced ? R.drawable.bg_pill_amber : R.drawable.bg_pill_slate
            );
            return;
        } else if (v == btnToggleAutonomous) {
            isAutonomousActive = !isAutonomousActive;
            if (engine != null) engine.setAutonomousAiMode(isAutonomousActive);
            btnToggleAutonomous.setText(isAutonomousActive ? "AUTO AI MASTERING: ACTIVE" : "AUTO AI MASTERING: MANUAL");
            btnToggleAutonomous.setBackgroundResource(
                isAutonomousActive ? R.drawable.bg_pill_blue : R.drawable.bg_pill_slate
            );
            badgeAiActive.setText(isAutonomousActive ? "AUTO AI" : "MANUAL");
            return;
        } else if (v == btnToggleManual) {
            if (layoutManualControls.getVisibility() == View.VISIBLE) {
                layoutManualControls.setVisibility(View.GONE);
                btnToggleManual.setText("Acoustic Fine-Tuning Controls");
            } else {
                layoutManualControls.setVisibility(View.VISIBLE);
                btnToggleManual.setText("Hide Acoustic Fine-Tuning");
            }
            return;
        }

        if (!isEnhancerActive) {
            if (checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) != android.content.pm.PackageManager.PERMISSION_GRANTED) {
                requestPermissions(new String[]{android.Manifest.permission.RECORD_AUDIO}, 1003);
                Toast.makeText(this, "Audio Record permission is required for AI Mastering", Toast.LENGTH_SHORT).show();
                return;
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && projectionManager != null) {
                try {
                    startActivityForResult(projectionManager.createScreenCaptureIntent(), REQUEST_MEDIA_PROJECTION);
                } catch (Throwable t) {
                    Log.e("Mx5icUI", "Failed ScreenCaptureIntent: " + t.getMessage(), t);
                    Toast.makeText(this, "Capture intent error: " + t.getMessage(), Toast.LENGTH_LONG).show();
                }
            }
        } else {
            stopAudioEnhancer();
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        if (requestCode == REQUEST_MEDIA_PROJECTION) {
            if (resultCode == RESULT_OK && data != null) {
                startAudioEnhancer(resultCode, data);
            } else {
                Toast.makeText(this, "Audio Capture Permission Denied", Toast.LENGTH_SHORT).show();
            }
        }
    }

    private void startAudioEnhancer(int resultCode, Intent data) {
        try {
            Intent serviceIntent = new Intent(this, AudioCaptureService.class);
            serviceIntent.putExtra(AudioCaptureService.EXTRA_RESULT_CODE, resultCode);
            serviceIntent.putExtra(AudioCaptureService.EXTRA_DATA, data);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) startForegroundService(serviceIntent);
            else startService(serviceIntent);

            isEnhancerActive = true;
            btnToggleStream.setText(R.string.btn_stop);
            btnToggleStream.setBackgroundResource(R.drawable.bg_pill_crimson);
            textStatus.setText(R.string.status_running);
            textStatus.setTextColor(0xFF29D9F5);
            uiHandler.postDelayed(statusUpdater, 400);
        } catch (Throwable t) {
            Log.e("Mx5icUI", "Error starting AudioCaptureService: " + t.getMessage(), t);
            Toast.makeText(this, "Service start error: " + t.getMessage(), Toast.LENGTH_LONG).show();
            isEnhancerActive = false;
        }
    }

    private void stopAudioEnhancer() {
        try {
            uiHandler.removeCallbacks(statusUpdater);
            stopService(new Intent(this, AudioCaptureService.class));
            isEnhancerActive = false;
            btnToggleStream.setText(R.string.btn_start);
            btnToggleStream.setBackgroundResource(R.drawable.bg_pill_blue);
            textStatus.setText(R.string.status_idle);
            textStatus.setTextColor(0xFF94A3B8);
            textAiGenre.setText("Scene: Ready to Analyze Stream");
            textAiDecision.setText("Reasoning: Standby");
        } catch (Throwable t) {
            Log.e("Mx5icUI", "Error stopping service: " + t.getMessage(), t);
        }
    }

    private void cycleHardwareProfile() {
        currentProfileIdx = (currentProfileIdx + 1) % profileNames.length;
        btnProfile.setText(profileNames[currentProfileIdx]);
        OnDeviceAudioEngine engine = AudioCaptureService.getAudioEngine();
        if (engine != null) {
            engine.setHardwareProfile(currentProfileIdx);
            seekSpatial.setProgress((int) (engine.getSpatial3dAmount() * 100));
            seekCrossfeed.setProgress((int) (engine.getCrossfeedAmount() * 100));
            seekBass.setProgress((int) (engine.getVirtualBassMix() * 100));
            seekDialogue.setProgress((int) (engine.getDialogueBoost() * 100));
            seekAncDepth.setProgress((int) engine.getAncReductionDb());
            labelSpatial.setText("3D Spatial Vocal Orbit: " + seekSpatial.getProgress() + "%");
            labelCrossfeed.setText("Binaural Crossfeed: " + seekCrossfeed.getProgress() + "%");
            labelBass.setText("Psychoacoustic Virtual Bass: " + seekBass.getProgress() + "%");
            labelDialogue.setText("Dialogue Clarity & De-Ess: " + seekDialogue.getProgress() + "%");
            labelAncDepth.setText("Spectral ANC Suppression: -" + seekAncDepth.getProgress() + " dB");
        }
        NativeAudioEffects effects = AudioCaptureService.getNativeAudioEffects();
        if (effects != null) effects.setHardwareProfile(currentProfileIdx);
    }

    @Override
    public void onProgressChanged(SeekBar seekBar, int progress, boolean fromUser) {
        OnDeviceAudioEngine engine = AudioCaptureService.getAudioEngine();
        if (seekBar == seekAncDepth) {
            labelAncDepth.setText("Spectral ANC Suppression: -" + progress + " dB");
            if (engine != null) engine.setAncReductionDb((float) progress);
        } else if (seekBar == seekSpatial) {
            labelSpatial.setText("3D Spatial Vocal Orbit: " + progress + "%");
            if (engine != null) engine.setSpatial3dAmount(progress / 100.0f);
        } else if (seekBar == seekCrossfeed) {
            labelCrossfeed.setText("Binaural Crossfeed: " + progress + "%");
            if (engine != null) engine.setCrossfeedAmount(progress / 100.0f);
        } else if (seekBar == seekBass) {
            labelBass.setText("Psychoacoustic Virtual Bass: " + progress + "%");
            if (engine != null) engine.setVirtualBassMix(progress / 100.0f);
        } else if (seekBar == seekDialogue) {
            labelDialogue.setText("Dialogue Clarity & De-Ess: " + progress + "%");
            if (engine != null) engine.setDialogueBoost(progress / 100.0f);
        }

        NativeAudioEffects effects = AudioCaptureService.getNativeAudioEffects();
        if (effects != null && engine != null) {
            effects.updateAiParameters(engine.getSpatial3dAmount(), engine.getVirtualBassMix(), engine.getDialogueBoost());
        }
    }

    @Override public void onStartTrackingTouch(SeekBar seekBar) {}
    @Override public void onStopTrackingTouch(SeekBar seekBar) {}
}
