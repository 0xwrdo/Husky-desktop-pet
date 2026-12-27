//! Natural local human TTS (Kokoro ONNX via rodio, with Windows OneCore fallback)
//! plus push-to-talk and continuous "Bruno" wake-word recognition (`System.Speech`).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Cursor, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use rodio::{Decoder, OutputStream, Sink};

pub struct JarvisVoice {
    pub enabled: bool,
    tx: mpsc::Sender<VoiceCmd>,
    speaking: Arc<AtomicBool>,
}

enum VoiceCmd {
    Speak(String),
    SpeakQueued(String),
    SetSpeed(f32),
    SetVoice(String),
    Stop,
}

#[derive(Debug)]
pub enum WakeEvent {
    WakeCalled,
    BargeIn,
    Command(String),
    Cancelled,
    Error(String),
}

pub struct WakeListener {
    tx: mpsc::Sender<String>,
}

fn find_kokoro_assets() -> Option<(PathBuf, PathBuf)> {
    let mut dirs = Vec::new();
    if let Some(la) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(la).join("HuskyVoice"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.join("tts"));
        }
    }
    for dir in dirs {
        let model = dir.join("kokoro-v1.0.int8.onnx");
        let voices = dir.join("voices-v1.0.bin");
        if model.exists() && voices.exists() {
            return Some((model, voices));
        }
    }
    None
}

impl JarvisVoice {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<VoiceCmd>();
        let speaking = Arc::new(AtomicBool::new(false));
        let speaking_worker = speaking.clone();
        std::thread::spawn(move || {
            let audio_out = OutputStream::try_default().ok();
            let mut active_sink: Option<Sink> = None;

            // Try persistent Kokoro ONNX neural voice worker first.
            let mut kokoro_proc = start_kokoro_worker();
            let mut phrase_cache: HashMap<String, Vec<u8>> = HashMap::new();

            // Pre-synthesize greeting once at startup so Bruno answers instantaneously when called!
            if let Some((ref mut k_stdin, ref mut k_stdout)) = kokoro_proc {
                if let Some(wav) =
                    synthesize_kokoro(k_stdin, k_stdout, "Hi Raunak! How may I help?")
                {
                    phrase_cache.insert("Hi Raunak! How may I help?".to_string(), wav);
                }
            }

            // Lazy fallback Windows OneCore ("Microsoft Mark") PowerShell synthesizer
            let mut sapi_stdin: Option<std::process::ChildStdin> = None;

            loop {
                let ev = rx.recv_timeout(Duration::from_millis(75));
                let is_queued = matches!(&ev, Ok(VoiceCmd::SpeakQueued(_)));
                match ev {
                    Ok(VoiceCmd::Stop) => {
                        if let Some(s) = active_sink.take() {
                            s.stop();
                        }
                        if let Some(ref mut si) = sapi_stdin {
                            let _ = writeln!(si, "__STOP__");
                            let _ = si.flush();
                        }
                        speaking_worker.store(false, Ordering::Relaxed);
                    }
                    Ok(VoiceCmd::SetSpeed(sp)) => {
                        let clamped = sp.clamp(0.75, 1.50);
                        phrase_cache.clear();
                        if let Some((ref mut k_stdin, _)) = kokoro_proc {
                            let _ = writeln!(k_stdin, "__SPEED__:{clamped:.2}");
                            let _ = k_stdin.flush();
                        }
                        if let Some(ref mut si) = sapi_stdin {
                            let rate = ((clamped - 1.0) * 6.0).round().clamp(-3.0, 4.0) as i32;
                            let _ = writeln!(si, "__RATE__:{rate}");
                            let _ = si.flush();
                        }
                    }
                    Ok(VoiceCmd::SetVoice(vname)) => {
                        phrase_cache.clear();
                        if let Some((ref mut k_stdin, _)) = kokoro_proc {
                            let _ = writeln!(k_stdin, "__VOICE__:{}", vname.trim());
                            let _ = k_stdin.flush();
                        }
                    }
                    Ok(VoiceCmd::Speak(raw_text)) | Ok(VoiceCmd::SpeakQueued(raw_text)) => {
                        let clean = clean_for_speech(&raw_text);
                        if clean.is_empty() {
                            continue;
                        }
                        if !is_queued {
                            if let Some(s) = active_sink.take() {
                                s.stop();
                            }
                        }

                        if let Some((_, ref handle)) = audio_out {
                            let cached = phrase_cache.get(&clean).cloned();
                            let wav_opt = if cached.is_some() {
                                cached
                            } else if let Some((ref mut k_stdin, ref mut k_stdout)) = kokoro_proc {
                                match synthesize_kokoro(k_stdin, k_stdout, &clean) {
                                    Some(wav) => Some(wav),
                                    None => {
                                        kokoro_proc = None;
                                        None
                                    }
                                }
                            } else {
                                None
                            };

                            if let Some(wav_bytes) = wav_opt {
                                if let Ok(dec) = Decoder::new(Cursor::new(wav_bytes)) {
                                    if is_queued {
                                        if let Some(ref sink) = active_sink {
                                            sink.append(dec);
                                            crate::actions::log_first_sound_if_pending();
                                            speaking_worker.store(true, Ordering::Relaxed);
                                            continue;
                                        }
                                    }
                                    if let Ok(sink) = Sink::try_new(handle) {
                                        sink.append(dec);
                                        crate::actions::log_first_sound_if_pending();
                                        active_sink = Some(sink);
                                        speaking_worker.store(true, Ordering::Relaxed);
                                        continue;
                                    }
                                }
                            }
                        }

                        if sapi_stdin.is_none() {
                            sapi_stdin = start_sapi_fallback();
                        }
                        if let Some(ref mut si) = sapi_stdin {
                            let b64 = base64_encode(clean.as_bytes());
                            if writeln!(si, "{b64}").is_err() || si.flush().is_err() {
                                sapi_stdin = None;
                            } else {
                                crate::actions::log_first_sound_if_pending();
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Some(ref s) = active_sink {
                            if s.empty() {
                                active_sink = None;
                                speaking_worker.store(false, Ordering::Relaxed);
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        Self {
            enabled: true,
            tx,
            speaking,
        }
    }

    pub fn speak(&self, text: &str) {
        if self.enabled {
            let _ = self.tx.send(VoiceCmd::Speak(text.to_string()));
        }
    }

    pub fn speak_queued(&self, text: &str) {
        if self.enabled {
            let _ = self.tx.send(VoiceCmd::SpeakQueued(text.to_string()));
        }
    }

    pub fn set_speed(&self, speed: f32) {
        let _ = self.tx.send(VoiceCmd::SetSpeed(speed));
    }

    pub fn set_voice(&self, voice: &str) {
        let _ = self.tx.send(VoiceCmd::SetVoice(voice.to_string()));
    }

    pub fn is_speaking(&self) -> bool {
        self.speaking.load(Ordering::Relaxed)
    }

    pub fn stop(&self) {
        self.speaking.store(false, Ordering::Relaxed);
        let _ = self.tx.send(VoiceCmd::Stop);
    }
}

fn start_kokoro_worker() -> Option<(
    std::process::ChildStdin,
    BufReader<std::process::ChildStdout>,
)> {
    let (model_path, voices_path) = find_kokoro_assets()?;
    let voice_name = std::env::var("BRUNO_VOICE").unwrap_or_else(|_| "af_heart".into());
    let lang = if voice_name.starts_with('b') {
        "en-gb"
    } else {
        "en-us"
    };

    let py_code = r#"
import sys, io, base64, soundfile as sf
from kokoro_onnx import Kokoro

model_p, voices_p, voice_name, lang = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
k = Kokoro(model_p, voices_p)
speed = 1.05
sys.stdout.write("__KOKORO_OK__\n")
sys.stdout.flush()

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    if line.startswith("__SPEED__:"):
        try:
            speed = max(0.75, min(1.50, float(line.split(":", 1)[1])))
        except Exception:
            pass
        continue
    if line.startswith("__VOICE__:"):
        nv = line.split(":", 1)[1].strip()
        if nv:
            voice_name = nv
            lang = "en-gb" if nv.startswith("b") else "en-us"
        continue
    try:
        text = base64.b64decode(line).decode("utf-8", errors="ignore").strip()
        if not text:
            sys.stdout.write("__ERR__\n")
            sys.stdout.flush()
            continue
        samples, sr = k.create(text, voice=voice_name, speed=speed, lang=lang)
        buf = io.BytesIO()
        sf.write(buf, samples, sr, format="WAV", subtype="PCM_16")
        b64 = base64.b64encode(buf.getvalue()).decode("ascii")
        sys.stdout.write("__WAV__:" + b64 + "\n")
        sys.stdout.flush()
    except Exception:
        sys.stdout.write("__ERR__\n")
        sys.stdout.flush()
"#;

    let mut cmd = Command::new("python");
    cmd.args([
        "-u",
        "-c",
        py_code,
        &model_path.to_string_lossy(),
        &voices_path.to_string_lossy(),
        &voice_name,
        lang,
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let mut child = cmd.spawn().ok()?;
    let stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let mut reader = BufReader::new(stdout);
    let mut ready = String::new();
    if reader.read_line(&mut ready).ok()? == 0 || ready.trim() != "__KOKORO_OK__" {
        let _ = child.kill();
        return None;
    }
    // Keep child alive via open pipe handles
    std::mem::forget(child);
    Some((stdin, reader))
}

fn synthesize_kokoro(
    stdin: &mut std::process::ChildStdin,
    stdout: &mut BufReader<std::process::ChildStdout>,
    text: &str,
) -> Option<Vec<u8>> {
    let b64_in = base64_encode(text.as_bytes());
    writeln!(stdin, "{b64_in}").ok()?;
    stdin.flush().ok()?;
    let mut line = String::new();
    if stdout.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let trimmed = line.trim();
    let payload = trimmed.strip_prefix("__WAV__:")?;
    base64_decode(payload)
}

fn start_sapi_fallback() -> Option<std::process::ChildStdin> {
    let ps_script = r#"
Add-Type -AssemblyName System.Speech
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
$synth.Volume = 95
$synth.Rate = 0
foreach ($v in $synth.GetInstalledVoices()) {
    if ($v.VoiceInfo.Name -like '*Zira*') {
        $synth.SelectVoice($v.VoiceInfo.Name)
        break
    }
}
while ($true) {
    $line = [Console]::In.ReadLine()
    if ($null -eq $line) { break }
    if ($line -eq "__STOP__") {
        $synth.SpeakAsyncCancelAll()
        continue
    }
    if ($line.StartsWith("__RATE__:")) {
        try { $synth.Rate = [int]($line.Substring(9)) } catch {}
        continue
    }
    try {
        $bytes = [Convert]::FromBase64String($line)
        $text = [System.Text.Encoding]::UTF8.GetString($bytes)
        $synth.SpeakAsyncCancelAll()
        $null = $synth.SpeakAsync($text)
    } catch {}
}
"#;
    let encoded = ps_encoded_command(ps_script);
    let mut cmd = Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-WindowStyle",
        "Hidden",
        "-EncodedCommand",
        &encoded,
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().ok()?;
    let stdin = child.stdin.take()?;
    std::mem::forget(child);
    Some(stdin)
}

fn has_whisper_python() -> bool {
    let mut cmd = Command::new("python");
    cmd.args(["-c", "import faster_whisper, sounddevice, numpy"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

pub fn list_mic_devices() -> Vec<(i32, String)> {
    let mut devs = vec![(-1, "Default Mic".to_string())];
    let py = "import sounddevice as sd\nseen=set()\nfor i,d in enumerate(sd.query_devices()):\n if d['max_input_channels']>0:\n  n=d['name'].strip()\n  if n not in seen and len(devs_ok:=n)>1:\n   seen.add(n); print(f'{i}|{n[:28]}')\n";
    let mut cmd = Command::new("python");
    cmd.args(["-c", py])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Some((idx_s, name)) = line.trim().split_once('|') {
                    if let Ok(idx) = idx_s.parse::<i32>() {
                        devs.push((idx, name.trim().to_string()));
                    }
                }
                if devs.len() >= 7 {
                    break;
                }
            }
        }
    }
    devs
}

const HOLD_TO_TALK_VK: i32 = 0x77; // F8 key
pub const HOLD_TO_TALK_KEY_NAME: &str = "F8";

fn spawn_whisper_ear() -> Option<std::process::Child> {
    let py_code = r#"
import os, sys, time, re, queue, threading, collections, gc, ctypes, traceback
os.environ["HF_HUB_DISABLE_SYMLINKS_WARNING"] = "1"

def _setup_cuda_dlls():
    cand_dirs = [
        os.path.join(os.environ.get("LOCALAPPDATA", ""), "Programs", "Ollama", "lib", "ollama", "cuda_v12"),
        os.path.join(os.environ.get("CUDA_PATH", ""), "bin") if os.environ.get("CUDA_PATH") else "",
    ]
    for d in cand_dirs:
        if d and os.path.isdir(d):
            os.environ["PATH"] = d + os.pathsep + os.environ.get("PATH", "")
            if hasattr(os, "add_dll_directory"):
                try:
                    os.add_dll_directory(d)
                except Exception:
                    pass
            for dll in ("cudart64_12.dll", "cublasLt64_12.dll", "cublas64_12.dll"):
                dp = os.path.join(d, dll)
                if os.path.isfile(dp):
                    try:
                        ctypes.CDLL(dp)
                    except Exception:
                        pass

_setup_cuda_dlls()

import numpy as np
import sounddevice as sd
from faster_whisper import WhisperModel

SR = 16000
BLOCK = 480
HANDS_FREE_SILENCE_FRAMES = 28  # ~0.84s of silence at 30ms/frame
HANDS_FREE_MAX_FRAMES = 1000    # 30.0s recording cap at 30ms/frame
VOCAB_PROMPT = "Bruno, VS Code, Antigravity, Chrome, Brave, Hey Bruno, Jarvis, Raunak, YouTube, Explorer, SkyDrive, OneDrive, Spotify, Minecraft."
VOCAB_HOTWORDS = "Bruno, VS Code, Antigravity, Chrome, Brave"

model = None
active_backend = "none"

def _emit_dbg(msg):
    sys.stdout.write(f"__VOICE_DBG__:{msg}\n")
    sys.stdout.flush()

def _emit_recognizer(msg):
    sys.stdout.write(f"__RECOGNIZER__:{msg}\n")
    sys.stdout.flush()

def _load_and_warm(name, device, ctype):
    kwargs = {"device": device, "compute_type": ctype}
    if device == "cpu":
        kwargs["cpu_threads"] = 4
    m = WhisperModel(name, **kwargs)
    warm_audio = np.zeros(SR, dtype=np.float32)
    segs, _ = m.transcribe(
        warm_audio,
        language="en",
        beam_size=1,
        best_of=1,
        condition_on_previous_text=False,
        vad_filter=False,
        initial_prompt=VOCAB_PROMPT,
        hotwords=VOCAB_HOTWORDS,
    )
    list(segs)
    return m

def _switch_to_cpu_fallback(reason):
    global model, active_backend
    try:
        del model
    except Exception:
        pass
    model = None
    gc.collect()
    model = _load_and_warm("base.en", "cpu", "int8")
    active_backend = "cpu_base"
    _emit_recognizer(f"Whisper fallback active: base.en (cpu int8) after CUDA failure ({reason})")

try:
    t0 = time.perf_counter()
    model = _load_and_warm("large-v3-turbo", "cuda", "int8_float16")
    active_backend = "gpu_turbo"
    _emit_recognizer(f"Whisper active: large-v3-turbo (cuda int8_float16, warmed in {time.perf_counter() - t0:.2f}s)")
except Exception as e:
    _switch_to_cpu_fallback(str(e))

audio_q = queue.Queue(maxsize=1200)
cmd_q = queue.Queue()

def stdin_reader():
    for line in sys.stdin:
        cmd_q.put(line.strip())
    cmd_q.put("__EOF__")

threading.Thread(target=stdin_reader, daemon=True).start()

def audio_cb(indata, frames, time_info, status):
    try:
        audio_q.put_nowait(indata[:, 0].copy())
    except queue.Full:
        pass

WAKE_RE = re.compile(
    r"(?i)(?:^|[\s,!\.\?])(?:hey\s+|hi\s+|ok(?:ay)?\s+|yo\s+|please\s+)?(?:bruno|buno|pruno|bruna|brunos|brono|brno|runo|jarvis|bro\s+no)\b[,:\.\-\s]*(.*)$"
)
HALLUCINATIONS = {
    "you", "thank you", "thanks", "thanks for watching", "bye", "okay", "hmm",
    "uh", "um", "yeah", "subtitles by", "amara.org"
}

def clean_text(t):
    t = re.sub(r"\s+", " ", (t or "").strip())
    low = re.sub(r"[^a-z0-9\s]", "", t.lower()).strip()
    if not low or low in HALLUCINATIONS or len(low) < 2:
        return ""
    return t

paused = False
wake_required = True
continuous_on = True
tts_playing = False
task_running = False
AWAKE_TIMEOUT_SECS = 60.0
awake_until = 0.0
last_reply_end = 0.0
ptt_active = False
hold_active = False
hold_buf = []
barge_in_active = False
barge_frames = 0
ptt_deadline = 0.0
mute_until = 0.0
mic_dev = None

def open_stream(dev):
    s = sd.InputStream(device=dev, samplerate=SR, channels=1, dtype="float32", blocksize=BLOCK, callback=audio_cb)
    s.start()
    return s

stream = open_stream(mic_dev)
sys.stdout.write("__READY__\n")
sys.stdout.flush()

preroll = collections.deque(maxlen=12)
buf = []
recording = False
speech_frames = 0
silence_frames = 0
noise_floor = 0.003

def flush_audio():
    while not audio_q.empty():
        try:
            audio_q.get_nowait()
        except queue.Empty:
            break

def transcribe_frames(frames, use_vad=False):
    audio = np.concatenate(frames)
    for attempt in range(2):
        try:
            seg_iter, _ = model.transcribe(
                audio,
                language="en",
                beam_size=1,
                best_of=1,
                condition_on_previous_text=False,
                vad_filter=use_vad,
                initial_prompt=VOCAB_PROMPT,
                hotwords=VOCAB_HOTWORDS,
            )
            segments = list(seg_iter)
            good_segs = []
            dropped = []
            for seg in segments:
                nsp = getattr(seg, "no_speech_prob", 0.0)
                alp = getattr(seg, "avg_logprob", 0.0)
                if nsp > 0.72 or alp < -1.35:
                    dropped.append(f"{seg.text!r}(nsp={nsp:.2f},alp={alp:.2f})")
                    continue
                good_segs.append(seg.text)
            txt = clean_text(" ".join(good_segs))
            if not txt and dropped:
                _emit_dbg("filtered_segs=" + ", ".join(dropped))
            return txt
        except Exception as e:
            _emit_dbg(f"transcribe exception attempt={attempt}: {e}")
            if active_backend == "gpu_turbo" and attempt == 0:
                _switch_to_cpu_fallback(f"transcribe error: {e}")
                continue
            raise

while True:
    while not cmd_q.empty():
        c = cmd_q.get_nowait()
        if c == "__EOF__":
            stream.stop(); stream.close(); sys.exit(0)
        elif c == "__PAUSE__" or c == "__CONT__:0":
            continuous_on = False
            if c == "__PAUSE__": paused = True
            recording = False; buf.clear(); ptt_active = False; barge_in_active = False; barge_frames = 0
        elif c == "__RESUME__" or c == "__CONT__:1":
            continuous_on = True; paused = False; flush_audio()
        elif c == "__WAKE_REQ__:0":
            wake_required = False
        elif c == "__WAKE_REQ__:1":
            wake_required = True
        elif c == "__TTS__:1":
            tts_playing = True
            awake_until = max(awake_until, time.time() + AWAKE_TIMEOUT_SECS)
            barge_frames = 0
            if not barge_in_active:
                recording = False; buf.clear()
        elif c == "__TTS__:0":
            if tts_playing:
                tts_playing = False
                last_reply_end = time.time()
                awake_until = max(awake_until, last_reply_end + AWAKE_TIMEOUT_SECS)
                barge_frames = 0
        elif c == "__TASK__:1":
            task_running = True
            awake_until = max(awake_until, time.time() + AWAKE_TIMEOUT_SECS)
        elif c == "__TASK__:0":
            task_running = False
            awake_until = max(awake_until, time.time() + AWAKE_TIMEOUT_SECS)
        elif c.startswith("__MIC_DEV__:"):
            try:
                val = int(c.split(":", 1)[1])
                mic_dev = None if val < 0 else val
                stream.stop(); stream.close()
                flush_audio()
                stream = open_stream(mic_dev)
            except Exception:
                pass
        elif c == "__PTT__":
            ptt_active = True
            ptt_deadline = time.time() + 9.0
            mute_until = 0.0
            recording = False; buf.clear(); speech_frames = 0; silence_frames = 0
            flush_audio()
        elif c == "__HOLD__:1":
            if not hold_active:
                hold_active = True
                mute_until = 0.0
                tts_playing = False
                ptt_active = False
                barge_in_active = False
                barge_frames = 0
                recording = False
                buf.clear()
                hold_buf = list(preroll)
                speech_frames = 0
                silence_frames = 0
                awake_until = max(awake_until, time.time() + AWAKE_TIMEOUT_SECS)
                sys.stdout.write("__WAKE__\n")
                sys.stdout.flush()
        elif c == "__HOLD__:0":
            if hold_active:
                hold_active = False
                # Drain any remaining buffered chunks captured right before release
                while not audio_q.empty():
                    try:
                        hold_buf.append(audio_q.get_nowait())
                    except queue.Empty:
                        break
                frames_held = hold_buf
                hold_buf = []
                if len(frames_held) >= 8:
                    eos_ts = time.time()
                    txt = transcribe_frames(frames_held, use_vad=False)
                    tx_ms = int((time.time() - eos_ts) * 1000)
                    if txt and len(txt) >= 3:
                        awake_until = time.time() + AWAKE_TIMEOUT_SECS
                        m = WAKE_RE.search(txt)
                        out_cmd = m.group(1).strip() if (m and len(m.group(1).strip()) >= 2) else txt
                        sys.stdout.write(f"__VOICE_TIMING__:{tx_ms}\n")
                        sys.stdout.write(f"__CMD__:{out_cmd}\n")
                        sys.stdout.flush()
                    else:
                        sys.stdout.write("__CANCEL__\n")
                        sys.stdout.flush()
                else:
                    sys.stdout.write("__CANCEL__\n")
                    sys.stdout.flush()

    now = time.time()
    if ptt_active and not recording and not hold_active and now > ptt_deadline:
        ptt_active = False
        sys.stdout.write("__CANCEL__\n")
        sys.stdout.flush()

    try:
        chunk = audio_q.get(timeout=0.04 if hold_active else 0.08)
    except queue.Empty:
        continue

    if hold_active:
        hold_buf.append(chunk)
        continue

    if paused and not ptt_active:
        continue
    if now < mute_until and not tts_playing:
        preroll.clear(); recording = False; buf.clear()
        continue

    rms = float(np.sqrt(np.mean(chunk * chunk)))

    # Instant 24/7 Barge-In Cut-off while Bruno's speaker is talking
    if tts_playing and not barge_in_active:
        preroll.append(chunk)
        if continuous_on:
            barge_thresh = max(0.020, noise_floor * 3.2)
            if rms > barge_thresh:
                barge_frames += 1
                if barge_frames >= 4:
                    barge_in_active = True
                    recording = True
                    buf = list(preroll)
                    speech_frames = barge_frames
                    silence_frames = 0
                    sys.stdout.write("__BARGE_IN__\n")
                    sys.stdout.flush()
            else:
                barge_frames = 0
        continue

    thresh = max(0.006, noise_floor * 2.4)
    if not recording:
        noise_floor = min(0.015, max(0.001, noise_floor * 0.96 + rms * 0.04))
        preroll.append(chunk)
        if rms > thresh:
            recording = True
            buf = list(preroll)
            speech_frames = 1
            silence_frames = 0
    else:
        buf.append(chunk)
        if rms > thresh * 0.75:
            speech_frames += 1
            silence_frames = 0
        else:
            silence_frames += 1

        max_sil = HANDS_FREE_SILENCE_FRAMES
        if silence_frames >= max_sil or len(buf) >= HANDS_FREE_MAX_FRAMES:
            frames_captured = buf
            n_speech = speech_frames
            was_ptt = ptt_active
            was_barge = barge_in_active
            buf = []
            recording = False
            speech_frames = 0
            silence_frames = 0
            barge_in_active = False
            barge_frames = 0
            if not was_barge and not was_ptt and n_speech < 4:
                continue

            try:
                eos_ts = time.time()
                txt = transcribe_frames(frames_captured, use_vad=False)
                tx_ms = int((time.time() - eos_ts) * 1000)
            except Exception:
                _emit_dbg("loop transcribe crash: " + traceback.format_exc().replace("\n", " | "))
                continue

            if not txt or len(txt) < 2:
                _emit_dbg(f"empty_or_short n_speech={n_speech} frames={len(frames_captured)} tx_ms={tx_ms} txt={txt!r}")
                continue

            is_awake = task_running or (eos_ts < awake_until)
            if was_ptt or was_barge or (continuous_on and (not wake_required or is_awake)):
                ptt_active = False
                awake_until = time.time() + AWAKE_TIMEOUT_SECS
                m = WAKE_RE.search(txt)
                out_cmd = m.group(1).strip() if (m and len(m.group(1).strip()) >= 2) else txt
                sys.stdout.write(f"__VOICE_TIMING__:{tx_ms}\n")
                sys.stdout.write(f"__CMD__:{out_cmd}\n")
                sys.stdout.flush()
            elif continuous_on:
                m = WAKE_RE.search(txt)
                if m:
                    awake_until = time.time() + AWAKE_TIMEOUT_SECS
                    rest = m.group(1).strip()
                    if len(rest) >= 2:
                        sys.stdout.write(f"__VOICE_TIMING__:{tx_ms}\n")
                        sys.stdout.write(f"__CMD__:{rest}\n")
                        sys.stdout.flush()
                    else:
                        sys.stdout.write("__WAKE__\n")
                        sys.stdout.flush()
                        mute_until = time.time() + 0.80
                        flush_audio()
                else:
                    _emit_dbg(f"asleep_no_wake txt={txt!r} n_speech={n_speech} thresh={thresh:.4f}")
"#;
    let mut cmd = Command::new("python");
    cmd.args(["-u", "-c", py_code])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn().ok()
}

fn spawn_ps_ear(encoded: &str) -> Option<std::process::Child> {
    let mut cmd = Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-WindowStyle",
        "Hidden",
        "-EncodedCommand",
        encoded,
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn().ok()
}

impl WakeListener {
    pub fn start<F>(on_event: F) -> Self
    where
        F: Fn(WakeEvent) + Send + Sync + 'static,
    {
        let (tx, rx) = mpsc::channel::<String>();
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        let enabled_state = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let enabled_for_thread = enabled_state.clone();
        let cb = std::sync::Arc::new(on_event);
        std::thread::spawn(move || {
            let ps_script = r#"
Add-Type -AssemblyName System.Speech
Add-Type -ReferencedAssemblies @("System.Speech") @"
using System;
using System.Collections.Concurrent;
using System.Speech.Recognition;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;

public class BrunoEar {
    private static bool MatchWake(string raw, out string cmd) {
        cmd = "";
        if (string.IsNullOrWhiteSpace(raw)) return false;
        string s = raw.Trim();
        var m = Regex.Match(s, @"(?i)^(?:hey\s+|hi\s+|ok(?:ay)?\s+|yo\s+|please\s+)?\b(?:bruno|jarvis)\b[\s,:\.\-]*(.*)$");
        if (m.Success) {
            cmd = (m.Groups[1].Value ?? "").Trim();
            return true;
        }
        var m2 = Regex.Match(s, @"(?i)\b(?:hey\s+|ok(?:ay)?\s+)?bruno\b[\s,:\.\-]*(.*)$");
        if (m2.Success) {
            cmd = (m2.Groups[1].Value ?? "").Trim();
            return true;
        }
        return false;
    }

    public static void Run() {
        var rec = new SpeechRecognitionEngine();
        rec.SetInputToDefaultAudioDevice();
        rec.InitialSilenceTimeout = TimeSpan.FromSeconds(5);
        rec.BabbleTimeout = TimeSpan.FromSeconds(1.5);
        rec.EndSilenceTimeout = TimeSpan.FromSeconds(0.85);
        rec.EndSilenceTimeoutAmbiguous = TimeSpan.FromSeconds(1.0);
        rec.MaxAlternates = 4;

        var choices = new Choices(new[] { "Bruno", "Hey Bruno", "Ok Bruno", "Okay Bruno", "Yo Bruno", "Hi Bruno", "Jarvis" });
        var gbWake = new GrammarBuilder();
        gbWake.Append(choices);
        var gWake = new Grammar(gbWake) { Name = "wake", Weight = 0.85f };

        var gbFull = new GrammarBuilder();
        gbFull.Append(choices);
        gbFull.AppendDictation();
        var gFull = new Grammar(gbFull) { Name = "full", Weight = 0.90f };

        var gDictWake = new DictationGrammar() { Name = "dict_wake", Weight = 0.30f };
        var dictFollow = new DictationGrammar() { Name = "dict_follow" };

        var events = new ConcurrentQueue<string>();
        var idleEvent = new AutoResetEvent(false);
        bool wakeMode = true;
        bool paused = false;
        bool switching = false;

        rec.SpeechRecognized += (s, e) => {
            if (!wakeMode || paused || e.Result == null) return;
            string gname = e.Result.Grammar != null ? e.Result.Grammar.Name : "";
            float minConf = gname == "dict_wake" ? 0.25f : 0.28f;
            if (e.Result.Confidence < minConf) {
                bool matchedAlt = false;
                foreach (var alt in e.Result.Alternates) {
                    string altCmd;
                    if (alt.Confidence >= 0.24f && MatchWake(alt.Text, out altCmd)) {
                        events.Enqueue(altCmd.Length >= 2 ? "CMD:" + altCmd : "WAKE");
                        matchedAlt = true;
                        break;
                    }
                }
                if (!matchedAlt) return;
                return;
            }
            var txt = (e.Result.Text ?? "").Trim();
            string cmdOut;
            if (gname == "wake") {
                events.Enqueue("WAKE");
            } else if (gname == "full") {
                if (MatchWake(txt, out cmdOut) && cmdOut.Length >= 2) {
                    events.Enqueue("CMD:" + cmdOut);
                } else {
                    events.Enqueue("WAKE");
                }
            } else if (MatchWake(txt, out cmdOut)) {
                events.Enqueue(cmdOut.Length >= 2 ? "CMD:" + cmdOut : "WAKE");
            } else {
                foreach (var alt in e.Result.Alternates) {
                    if (alt.Confidence >= 0.24f && MatchWake(alt.Text, out cmdOut)) {
                        events.Enqueue(cmdOut.Length >= 2 ? "CMD:" + cmdOut : "WAKE");
                        break;
                    }
                }
            }
        };

        rec.RecognizeCompleted += (s, e) => {
            idleEvent.Set();
            if (wakeMode && !paused && !switching) {
                Task.Delay(120).ContinueWith(_ => {
                    try {
                        if (wakeMode && !paused && !switching) {
                            rec.RecognizeAsync(RecognizeMode.Multiple);
                        }
                    } catch {}
                });
            }
        };

        Action stopAsyncSafe = () => {
            idleEvent.Reset();
            try {
                rec.RecognizeAsyncCancel();
                idleEvent.WaitOne(1200);
            } catch {}
            Thread.Sleep(60);
        };

        Action startWake = () => {
            switching = true;
            stopAsyncSafe();
            wakeMode = true;
            try {
                rec.UnloadAllGrammars();
                rec.LoadGrammar(gWake);
                rec.LoadGrammar(gFull);
                rec.LoadGrammar(gDictWake);
                if (!paused) rec.RecognizeAsync(RecognizeMode.Multiple);
            } catch {}
            switching = false;
        };

        Action<int> listenFollowup = (delayMs) => {
            switching = true;
            wakeMode = false;
            stopAsyncSafe();
            if (delayMs > 60) Thread.Sleep(delayMs);
            try {
                rec.UnloadAllGrammars();
                rec.LoadGrammar(dictFollow);
                var r = rec.Recognize(TimeSpan.FromSeconds(8));
                if (r != null && !string.IsNullOrWhiteSpace(r.Text)) {
                    Console.Out.WriteLine("__CMD__:" + r.Text.Trim());
                } else {
                    Console.Out.WriteLine("__CANCEL__");
                }
            } catch {
                Console.Out.WriteLine("__CANCEL__");
            }
            Console.Out.Flush();
            startWake();
        };

        var stdinQueue = new ConcurrentQueue<string>();
        bool eof = false;
        Task.Run(() => {
            string line;
            while ((line = Console.In.ReadLine()) != null) {
                stdinQueue.Enqueue(line.Trim());
            }
            eof = true;
        });

        rec.LoadGrammar(gWake);
        rec.LoadGrammar(gFull);
        rec.LoadGrammar(gDictWake);
        Console.Out.WriteLine("__READY__");
        Console.Out.Flush();
        rec.RecognizeAsync(RecognizeMode.Multiple);

        while (!eof) {
            string cmd;
            while (stdinQueue.TryDequeue(out cmd)) {
                if (cmd == "__PAUSE__") {
                    switching = true;
                    paused = true;
                    stopAsyncSafe();
                    switching = false;
                }
                else if (cmd == "__RESUME__") { paused = false; startWake(); }
                else if (cmd == "__PTT__") { listenFollowup(40); }
            }
            string ev;
            while (events.TryDequeue(out ev)) {
                if (ev.StartsWith("CMD:")) {
                    Console.Out.WriteLine("__CMD__:" + ev.Substring(4));
                    Console.Out.Flush();
                } else if (ev == "WAKE") {
                    Console.Out.WriteLine("__WAKE__");
                    Console.Out.Flush();
                    listenFollowup(1350);
                }
            }
            Thread.Sleep(40);
        }
        try { rec.Dispose(); } catch {}
    }
}
"@
[BrunoEar]::Run()
"#;
            let encoded = ps_encoded_command(ps_script);
            let use_whisper = has_whisper_python();
            if !use_whisper {
                let msg = "[voice] Whisper (faster_whisper/sounddevice/numpy) unavailable — using Windows fallback recognizer (System.Speech)";
                eprintln!("{msg}");
                crate::actions::log_to_file(msg);
            }
            loop {
                let mut active_recognizer = "Windows fallback recognizer (System.Speech)";
                let child_opt = if use_whisper {
                    if let Some(c) = spawn_whisper_ear() {
                        active_recognizer = "Whisper (starting large-v3-turbo cuda int8_float16, cpu base.en fallback ready)";
                        Some(c)
                    } else {
                        crate::actions::log_to_file("[voice] Whisper spawn failed — falling back to Windows recognizer (System.Speech)");
                        spawn_ps_ear(&encoded)
                    }
                } else {
                    spawn_ps_ear(&encoded)
                };
                let Some(mut child) = child_opt else {
                    crate::actions::log_to_file(
                        "[voice] ERROR: Failed to start any speech recognizer.",
                    );
                    cb(WakeEvent::Error(
                        "Failed to start Bruno voice listener.".into(),
                    ));
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    continue;
                };
                let rec_msg = format!(
                    "[voice] Speech recognizer in use: {active_recognizer} (hold-to-talk key: {HOLD_TO_TALK_KEY_NAME})"
                );
                eprintln!("{rec_msg}");
                crate::actions::log_to_file(&rec_msg);
                let Some(mut stdin) = child.stdin.take() else {
                    let _ = child.kill();
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    continue;
                };
                let Some(stdout) = child.stdout.take() else {
                    let _ = child.kill();
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    continue;
                };
                if let Some(stderr) = child.stderr.take() {
                    let cb_err = cb.clone();
                    std::thread::spawn(move || {
                        let rdr = BufReader::new(stderr);
                        let mut first = true;
                        for line in rdr.lines().map_while(Result::ok) {
                            let msg = line.trim().to_string();
                            if msg.is_empty() {
                                continue;
                            }
                            crate::actions::log_to_file(&format!("[voice-stderr] {msg}"));
                            if first {
                                first = false;
                                cb_err(WakeEvent::Error(format!("Mic: {msg}")));
                            }
                        }
                    });
                }

                if !enabled_for_thread.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = writeln!(stdin, "__PAUSE__");
                    let _ = stdin.flush();
                }

                let rx_clone = rx.clone();
                let en_clone = enabled_for_thread.clone();
                std::thread::spawn(move || loop {
                    let msg = {
                        let Ok(guard) = rx_clone.lock() else { break };
                        guard.recv_timeout(std::time::Duration::from_millis(200))
                    };
                    match msg {
                        Ok(m) => {
                            if m == "__PAUSE__" {
                                en_clone.store(false, std::sync::atomic::Ordering::Relaxed);
                            } else if m == "__RESUME__" {
                                en_clone.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                            if writeln!(stdin, "{m}").is_err() || stdin.flush().is_err() {
                                break;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                });

                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    let t = line.trim();
                    if t == "__READY__" {
                        continue;
                    } else if let Some(dbg_msg) = t.strip_prefix("__VOICE_DBG__:") {
                        crate::actions::log_to_file(&format!("[voice-dbg] {}", dbg_msg.trim()));
                    } else if let Some(rec_info) = t.strip_prefix("__RECOGNIZER__:") {
                        let msg = format!("[voice] {rec_info}");
                        eprintln!("{msg}");
                        crate::actions::log_to_file(&msg);
                    } else if t == "__BARGE_IN__" {
                        cb(WakeEvent::BargeIn);
                    } else if t == "__WAKE__" {
                        cb(WakeEvent::WakeCalled);
                    } else if let Some(ms_str) = t.strip_prefix("__VOICE_TIMING__:") {
                        if let Ok(ms) = ms_str.trim().parse::<u64>() {
                            crate::actions::mark_speech_end(ms);
                        }
                    } else if let Some(cmd_txt) = t.strip_prefix("__CMD__:") {
                        let clean_cmd = cmd_txt.trim().to_string();
                        crate::actions::log_to_file(&format!("[whisper] heard: {clean_cmd:?}"));
                        cb(WakeEvent::Command(clean_cmd));
                    } else if t == "__CANCEL__" {
                        cb(WakeEvent::Cancelled);
                    }
                }
                let _ = child.kill();
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });

        // Global Hold-to-Talk hotkey watcher (F8: hold to record with no silence cut-off, release to transcribe)
        #[cfg(windows)]
        {
            let hold_tx = tx.clone();
            std::thread::spawn(move || {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
                let mut was_down = false;
                loop {
                    let down = unsafe { (GetAsyncKeyState(HOLD_TO_TALK_VK) as u16 & 0x8000) != 0 };
                    if down && !was_down {
                        was_down = true;
                        let _ = hold_tx.send("__HOLD__:1".into());
                    } else if !down && was_down {
                        was_down = false;
                        let _ = hold_tx.send("__HOLD__:0".into());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
            });
        }

        crate::actions::log_to_file("[voice] Hold-to-talk listener ready on key F8");
        Self { tx }
    }

    pub fn trigger_ptt(&self) {
        let _ = self.tx.send("__PTT__".into());
    }

    pub fn set_continuous(&self, on: bool) {
        let _ = self
            .tx
            .send(if on { "__CONT__:1" } else { "__CONT__:0" }.into());
    }

    pub fn set_wake_required(&self, req: bool) {
        let _ = self.tx.send(
            if req {
                "__WAKE_REQ__:1"
            } else {
                "__WAKE_REQ__:0"
            }
            .into(),
        );
    }

    pub fn set_speaking(&self, speaking: bool) {
        let _ = self
            .tx
            .send(if speaking { "__TTS__:1" } else { "__TTS__:0" }.into());
    }

    pub fn set_task_running(&self, running: bool) {
        let _ = self
            .tx
            .send(if running { "__TASK__:1" } else { "__TASK__:0" }.into());
    }

    pub fn set_mic_device(&self, dev_idx: i32) {
        let _ = self.tx.send(format!("__MIC_DEV__:{dev_idx}"));
    }
}

fn clean_for_speech(input: &str) -> String {
    let mut out = String::new();
    let mut in_action = false;
    let input = input.replace(":)", "").replace('\u{1F43E}', "");
    for ch in input.chars() {
        if ch == '*' {
            in_action = !in_action;
            continue;
        }
        if !in_action && !matches!(ch, '`' | '#' | '[' | ']') {
            out.push(ch);
        }
    }
    let normalized: String = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() > 360 {
        normalized.chars().take(360).collect()
    } else {
        normalized
    }
}

fn ps_encoded_command(script: &str) -> String {
    let mut utf16 = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    base64_encode(&utf16)
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((bytes.len() + 2) / 3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input
        .bytes()
        .filter(|&b| !b.is_ascii_whitespace())
        .collect();
    if clean.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let c = if chunk[2] == b'=' {
            None
        } else {
            Some(val(chunk[2])?)
        };
        let d = if chunk[3] == b'=' {
            None
        } else {
            Some(val(chunk[3])?)
        };
        out.push((a << 2) | (b >> 4));
        if let Some(c_v) = c {
            out.push((b << 4) | (c_v >> 2));
            if let Some(d_v) = d {
                out.push((c_v << 6) | d_v);
            }
        }
    }
    Some(out)
}
