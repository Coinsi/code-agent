"""Optional CPU adapters used by codeagent local-search and transcribe.

Install onnxruntime/numpy/tokenizers for multilingual MiniLM embeddings or
faster-whisper for speech in a trusted Python environment. No model downloads.
The Rust parent supplies only approved input bytes via stdin.
"""
import os,sys,json
from functools import lru_cache
from pathlib import Path
os.environ.update(HF_HUB_OFFLINE="1",TRANSFORMERS_OFFLINE="1",TOKENIZERS_PARALLELISM="false",
                  HF_HUB_DISABLE_TELEMETRY="1",OMP_NUM_THREADS="2",OPENBLAS_NUM_THREADS="1",MKL_NUM_THREADS="1")

@lru_cache(maxsize=1)
def load_embedding(folder):
    from tokenizers import Tokenizer
    import numpy as np
    import onnxruntime as ort
    tk=Tokenizer.from_file(str(folder/"tokenizer.json"))
    tk.enable_truncation(max_length=128)
    pad=tk.token_to_id("<pad>")
    if pad is None:raise ValueError("Expected a multilingual MiniLM tokenizer")
    tk.enable_padding(pad_id=pad,pad_token="<pad>")
    options=ort.SessionOptions()
    options.intra_op_num_threads=2
    options.inter_op_num_threads=1
    options.enable_mem_pattern=False
    model=ort.InferenceSession(str(folder/"model_quantized.onnx"),sess_options=options,providers=["CPUExecutionProvider"])
    inputs={x.name for x in model.get_inputs()}
    return tk,model,inputs,ort.__version__
def encode(folder,q):
    import numpy as np
    tk,model,inputs,version=load_embedding(folder)
    vectors=[]
    texts=q["texts"]
    for index in range(0,len(texts),8):
        seq=tk.encode_batch(texts[index:index+8])
        batch={"input_ids":np.array([e.ids for e in seq],dtype=np.int64),
               "attention_mask":np.array([e.attention_mask for e in seq],dtype=np.int64),
               "token_type_ids":np.array([e.type_ids for e in seq],dtype=np.int64)}
        token=model.run(None,{k:v for k,v in batch.items() if k in inputs})[0]
        if token.ndim!=3:raise ValueError("expected last hidden state")
        mask=batch["attention_mask"][...,None].astype(np.float32)
        vec=np.sum(token*mask,axis=1)/np.maximum(mask.sum(axis=1),1)
        vec/=np.maximum(np.linalg.norm(vec,axis=1,keepdims=True),1e-9)
        vectors.extend(vec.round(7).tolist())
    return {"vectors":vectors,"dimensions":len(vectors[0]),"runtime":"onnxruntime "+version}
@lru_cache(maxsize=1)
def load_speech(folder):
    from faster_whisper import WhisperModel
    return WhisperModel(str(folder),device="cpu",compute_type="int8",cpu_threads=2,num_workers=1,local_files_only=True)

def speech(folder,q):
    import wave,io,base64
    import numpy as np
    data=base64.b64decode(q["wav"],validate=True)
    # Decode PCM only. Never resolve input URLs or external media references.
    with wave.open(io.BytesIO(data),"rb") as f:
        if f.getsampwidth()!=2 or f.getnchannels() not in (1,2) or not 8000<=f.getframerate()<=96000:
            raise ValueError("expected 16-bit PCM WAV, mono or stereo at 8-96 kHz")
        rate=f.getframerate()
        if not 0<f.getnframes()<=rate*300:raise ValueError("expected 1 sample through 300 seconds")
        samples=np.frombuffer(f.readframes(f.getnframes()),dtype="<i2")
        if samples.size!=f.getnchannels()*f.getnframes():raise ValueError("truncated audio")
        mono=samples.astype(np.float32).reshape(-1,f.getnchannels()).mean(axis=1)/32768.
    if rate!=16000:
        from fractions import Fraction
        # Linear resampling with a low-pass average for high-rate speech.
        ratio=Fraction(16000,rate)
        if rate>32000:
            window=round(rate/16000)
            mono=np.convolve(mono,np.ones(window,dtype=np.float32)/window,mode="same")
        mono=np.interp(np.arange(int(len(mono)*ratio))/float(ratio),np.arange(len(mono)),mono).astype(np.float32)
    if not len(mono) or np.max(np.abs(mono))<0.001:raise ValueError("no audible speech")
    model=load_speech(folder)
    segments,info=model.transcribe(mono,language=q.get("language"),beam_size=3,condition_on_previous_text=False,
                                   temperature=0.0,word_timestamps=False)
    lines=[{"start":round(s.start,3),"end":round(s.end,3),"text":s.text.strip()} for s in segments if s.text.strip()]
    return {"text":" ".join(s["text"] for s in lines),"segments":lines,"duration":len(mono)/16000,"language":info.language,"runtime":"faster-whisper CPU int8"}
def framed(folder):
    # Each request is independent. Cache model weights only; no chat or audio
    # history. Exit on any framing/model error so a caller cannot reuse a
    # partially consumed response.
    import struct
    while True:
        head=sys.stdin.buffer.read(4)
        if not head:
            return
        size,=struct.unpack("<I",head)
        if not 0<size<=25*1024*1024:
            raise ValueError("invalid frame length")
        data=sys.stdin.buffer.read(size)
        if len(data)!=size:
            raise ValueError("truncated input")
        q=json.loads(data)
        result={"version":1,"result":dispatch(folder,q)}
        frame=json.dumps(result,separators=(",",":"),ensure_ascii=False,allow_nan=False).encode("utf8")
        sys.stdout.buffer.write(struct.pack("<I",len(frame)))
        sys.stdout.buffer.write(frame)
        sys.stdout.buffer.flush()
        del data, q, result, frame

def dispatch(path,q):
    return {"embedding":encode,"speech":speech}[q["kind"]](path,q)
def main():
    persistent=sys.argv[1:2]==["--frames"]
    args=sys.argv[2:] if persistent else sys.argv[1:]
    if len(args)==2:sys.path.insert(0,args[1])
    path=Path(args[0])
    if not path.is_absolute() or not path.is_dir():raise ValueError("expected absolute local model directory")
    if persistent:
        return framed(path)
    q=json.loads(sys.stdin.buffer.read(25*1024*1024))
    data=dispatch(path,q)
    sys.stdout.buffer.write(json.dumps(data,separators=(",",":"),ensure_ascii=False,allow_nan=False).encode("utf8"))
if __name__=="__main__":
    try:main()
    except Exception as err:
        print(type(err).__name__+" "+str(err).split("\n")[0][:440],file=sys.stderr)
        raise SystemExit(1)
