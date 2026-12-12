package com.patronhubdevs.bootforge;

public interface ProgressListener {
    void onProgress(int phase, long done, long total);
}
