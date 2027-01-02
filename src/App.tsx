import { useCallback, useEffect, useMemo, useState, type DragEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import { Clapperboard, FilePlus2, FolderOpen, HardDriveDownload, Import, Layers3, Minus, Play, Plus, Redo2, Save, Scissors, Settings2, Sparkles, Undo2, Video, Waves, X } from "lucide-react";
import "./styles.css";

type ProjectInfo = { projectId: string; name: string; revision: number; nextId: number; cleanShutdown: boolean };
type ProjectConfig = { fpsNum: number; fpsDen: number; sampleRate: number };
type Entity = { id: string; kind: "asset" | "track" | "clip"; parentId: string | null; sourceAssetId: string | null; name: string | null; startFrame: number | null; sourceInFrame: number | null; sourceOutFrame: number | null; mediaStatus: string | null };
type Snapshot = { info: ProjectInfo; config: ProjectConfig; entities: Entity[]; undoTarget: number | null; redoTarget: number | null };
type Receipt = { transactionId: string; revision: number; affectedEntities: string[]; replayed: boolean };
const FILTERS = [{ name: "AI Video Studio project", extensions: ["avs"] }];
const MEDIA_FILTERS = [{ name: "Video, audio and images", extensions: ["mp4", "mov", "m4v", "mkv", "webm", "wav", "mp3", "m4a", "aac", "png", "jpg", "jpeg", "webp"] }];
const withAvsExtension = (path: string) => path.toLowerCase().endsWith(".avs") ? path : path + ".avs";
const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);

function App() {
  const [project, setProject] = useState<Snapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("Create or open a .avs project to begin.");
  const [error, setError] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [playheadFrame, setPlayheadFrame] = useState(0);
  const [clipDurationFrames, setClipDurationFrames] = useState(125);
  const [timelineSeconds, setTimelineSeconds] = useState(30);
  const [aiOpen, setAiOpen] = useState(false);
  const [mobilePanel, setMobilePanel] = useState<"media" | "inspector" | null>(null);

  const tracks = useMemo(() => project?.entities.filter(item => item.kind === "track") ?? [], [project]);
  const assets = useMemo(() => project?.entities.filter(item => item.kind === "asset") ?? [], [project]);
  const clips = useMemo(() => project?.entities.filter(item => item.kind === "clip") ?? [], [project]);
  const selected = project?.entities.find(item => item.id === selectedId) ?? null;
  const timelineFrames = project ? Math.max(1, Math.round((project.config.fpsNum / project.config.fpsDen) * timelineSeconds)) : Math.round(25 * timelineSeconds);

  useEffect(() => {
    setPlayheadFrame(value => Math.min(value, timelineFrames));
  }, [timelineFrames]);

  const run = useCallback(async <T,>(label: string, action: () => Promise<T>): Promise<T | null> => {
    setBusy(true); setError("");
    try { const result = await action(); setNotice(label); return result; }
    catch (cause) { setError(errorText(cause)); setNotice("Action failed"); return null; }
    finally { setBusy(false); }
  }, []);

  const refresh = useCallback(async () => {
    const result = await invoke<Snapshot>("project_snapshot");
    setProject(result);
    if (selectedId && !result.entities.some(item => item.id === selectedId)) setSelectedId(null);
    return result;
  }, [selectedId]);

  const createProject = async () => {
    const path = await save({ defaultPath: "Untitled Project.avs", filters: FILTERS });
    if (!path) return;
    const projectPath = withAvsExtension(path);
    const name = projectPath.split(/[\\/]/).pop()?.replace(/\.avs$/i, "") || "Untitled Project";
    await run("Project created and ready", async () => {
      const result = await invoke<Snapshot>("create_project", { path: projectPath, name, fpsNum: 25, fpsDen: 1, sampleRate: 48000 });
      setProject(result); setSelectedId(null);
    });
  };

  const openProject = async () => {
    const path = await open({ multiple: false, directory: false, filters: FILTERS });
    if (typeof path !== "string") return;
    await run("Project opened", async () => {
      const result = await invoke<Snapshot>("open_project", { path });
      setProject(result); setSelectedId(null);
    });
  };

  const closeProject = async () => await run("Project closed", async () => {
    await invoke("close_project"); setProject(null); setSelectedId(null);
  });

  const saveProject = async () => {
    const info = await run<ProjectInfo>("Project saved to the .avs database", () => invoke<ProjectInfo>("save_project"));
    if (info) setProject(current => current ? { ...current, info } : current);
  };

  const importMedia = async () => {
    const paths = await open({ multiple: true, directory: false, filters: MEDIA_FILTERS });
    if (!paths) return;
    const list = Array.isArray(paths) ? paths : [paths];
    await run("Media linked to this project", async () => {
      try {
        for (const path of list) await invoke<Receipt>("import_media", { path });
      } finally {
        // Import is currently one transaction per file. Refresh even if a
        // later file fails, so earlier successful imports remain visible.
        await refresh();
      }
    });
  };

  const relinkSelectedAsset = async () => {
    if (!selected || selected.kind !== "asset") return;
    try {
      const path = await open({ multiple: false, directory: false, filters: MEDIA_FILTERS });
      if (typeof path !== "string") return;
      const result = await run<Receipt>("Media relinked to the selected file", () => invoke<Receipt>("relink_media", { assetId: selected.id, path }));
      if (result) await refresh();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  const addTrack = async () => {
    const result = await run<Receipt>("Track created", () => invoke<Receipt>("create_track", { name: "Video " + (tracks.length + 1) }));
    if (result) await refresh();
  };

  const addToTimeline = async (asset: Entity) => {
    let availableTracks = tracks;
    if (!availableTracks.length) {
      const created = await run<Receipt>("Track created", () => invoke<Receipt>("create_track", { name: "Video 1" }));
      if (!created) return;
      const fresh = await refresh();
      availableTracks = fresh.entities.filter(item => item.kind === "track");
    }
    const track = availableTracks[0];
    const endFrame = clips.reduce((end, clip) => clip.parentId === track.id ? Math.max(end, (clip.startFrame ?? 0) + Math.max(1, (clip.sourceOutFrame ?? 0) - (clip.sourceInFrame ?? 0))) : end, 0);
    const result = await run<Receipt>("Clip added to timeline", () => invoke<Receipt>("create_clip", {
      trackId: track.id, assetId: asset.id, startFrame: endFrame,
      sourceInFrame: 0, sourceOutFrame: Math.max(1, clipDurationFrames)
    }));
    if (result) { await refresh(); setSelectedId(result.affectedEntities[0] ?? null); }
  };

  const moveClip = async (clip: Entity, trackId: string, startFrame: number) => {
    if (busy) return null;
    const result = await run<Receipt>("Clip moved", () => invoke<Receipt>("move_clip", { clipId: clip.id, trackId, startFrame: Math.max(0, startFrame) }));
    // The inspector edits optimistically; always reload Rust's authoritative
    // snapshot so rejected moves cannot leave a false position on screen.
    await refresh();
    return result;
  };

  const applyTrim = async () => {
    if (!selected || selected.kind !== "clip") return;
    const sourceInFrame = Number((document.getElementById("source-in-frame") as HTMLInputElement | null)?.value);
    const sourceOutFrame = Number((document.getElementById("source-out-frame") as HTMLInputElement | null)?.value);
    if (!Number.isSafeInteger(sourceInFrame) || !Number.isSafeInteger(sourceOutFrame) || sourceInFrame < 0 || sourceOutFrame <= sourceInFrame) { setError("Trim requires whole frames, with source in at least zero and source out after source in."); return; }
    const result = await run<Receipt>("Clip trim saved", () => invoke<Receipt>("trim_clip", { clipId: selected.id, sourceInFrame, sourceOutFrame }));
    if (result) await refresh();
  };

  const splitSelected = async () => {
    if (!selected || selected.kind !== "clip") return;
    const result = await run<Receipt>("Clip split", () => invoke<Receipt>("split_clip", { clipId: selected.id, splitAtFrame: playheadFrame }));
    if (result) await refresh();
  };

  const deleteSelectedClip = async () => {
    if (!selected || selected.kind !== "clip") return;
    const result = await run<Receipt>("Clip deleted · undo is available", () => invoke<Receipt>("delete_entity", { entityId: selected.id }));
    if (result) { setSelectedId(null); await refresh(); }
  };

  const renameSelectedTrack = async () => {
    if (!selected || selected.kind !== "track") return;
    const name = String((document.getElementById("track-name") as HTMLInputElement | null)?.value ?? "").trim();
    if (!name) { setError("Track name cannot be empty."); return; }
    const result = await run<Receipt>("Track renamed", () => invoke<Receipt>("rename_track", { trackId: selected.id, name }));
    if (result) await refresh();
  };

  const history = async (direction: "undo" | "redo") => {
    if (!project || busy) return;
    const targetRevision = direction === "undo" ? project.undoTarget : project.redoTarget;
    if (targetRevision === null) return;
    const expectedRevision = project.info.revision;
    const result = await run<Receipt>(
      direction === "undo" ? "Undo complete" : "Redo complete",
      () => invoke<Receipt>(direction === "undo" ? "undo_project" : "redo_project", { targetRevision, expectedRevision })
    );
    if (result) await refresh();
  };

  const makeBackup = async () => {
    if (!project) return;
    const destination = await save({ defaultPath: project.info.name + "-backup.avs", filters: FILTERS });
    if (destination) await run("Validated backup created", () => invoke("backup_project", { destination: withAvsExtension(destination) }));
  };

  const restoreBackup = async () => {
    const backup = await open({ multiple: false, directory: false, filters: FILTERS });
    if (typeof backup !== "string") return;
    const destination = await save({ defaultPath: "Restored Project.avs", filters: FILTERS });
    if (!destination) return;
    await run("Backup restored and opened", async () => {
      const result = await invoke<Snapshot>("restore_project", { backup, destination: withAvsExtension(destination) });
      setProject(result); setSelectedId(null);
    });
  };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const editingText = !!target && (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName));
      if (editingText || busy) return;
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
        event.preventDefault(); void saveProject();
      } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "z") {
        event.preventDefault(); void history(event.shiftKey ? "redo" : "undo");
      } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "y") {
        event.preventDefault(); void history("redo");
      } else if (event.key === "Escape") setAiOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const handleDrop = (event: DragEvent<HTMLDivElement>, trackId: string) => {
    event.preventDefault();
    if (busy) return;
    const clipId = event.dataTransfer.getData("application/x-avs-clip");
    const clip = clips.find(item => item.id === clipId);
    if (!clip) return;
    const bounds = event.currentTarget.getBoundingClientRect();
    const ratio = Math.min(1, Math.max(0, (event.clientX - bounds.left) / bounds.width));
    void moveClip(clip, trackId, Math.round(ratio * timelineFrames));
  };

  const renderClip = (clip: Entity) => {
    const duration = Math.max(1, (clip.sourceOutFrame ?? 1) - (clip.sourceInFrame ?? 0));
    const left = Math.min(100, Math.max(0, ((clip.startFrame ?? 0) / timelineFrames) * 100));
    const width = Math.min(100 - left, Math.max(2, (duration / timelineFrames) * 100));
    const source = assets.find(asset => asset.id === clip.sourceAssetId);
    return <button key={clip.id} className={"clip " + (selectedId === clip.id ? "clip-selected" : "")}
      style={{ left: left + "%", width: width + "%" }} draggable
      onDragStart={event => event.dataTransfer.setData("application/x-avs-clip", clip.id)}
      onClick={() => setSelectedId(clip.id)} title={(source?.name ?? "Media clip") + " · drag to move"}>
      <span>{source?.name ?? "Clip"}</span><small>{clip.startFrame ?? 0}f · {duration}f</small>
    </button>;
  };

  return <main className="app-shell">
    <h1 className="sr-only">AI Video Studio editor</h1>
    <header className="topbar">
      <div className="brand"><span className="brand-icon"><Clapperboard size={19} /></span><span>AI VIDEO <b>STUDIO</b></span><small>V1 · LOCAL</small></div>
      <div className="project-heading"><h1>{project?.info.name ?? "No project open"}</h1>{project && <span>Revision {project.info.revision} · {project.config.fpsNum}/{project.config.fpsDen} FPS</span>}</div>
      <div className="top-actions">
        <button onClick={createProject} disabled={busy || !!project} title={project ? "Close the current project before creating another" : "Create a new project"}><FilePlus2 size={16} /> New</button>
        <button onClick={openProject} disabled={busy || !!project} title={project ? "Close the current project before opening another" : "Open an existing project"}><FolderOpen size={16} /> Open</button>
        <button onClick={importMedia} disabled={!project || busy}><Import size={16} /> Import</button>
        <button onClick={closeProject} disabled={!project || busy}>Close</button>
        <button onClick={saveProject} disabled={!project || busy}><Save size={16} /> Save</button>
        <button onClick={makeBackup} disabled={!project || busy}><HardDriveDownload size={16} /> Backup</button>
        <button onClick={restoreBackup} disabled={!!project || busy}>Restore</button>
        <button className="mobile-only" aria-controls="project-media-panel" aria-expanded={mobilePanel === "media"} onClick={() => setMobilePanel(value => value === "media" ? null : "media")}>Media</button>
        <button className="mobile-only" aria-controls="project-inspector-panel" aria-expanded={mobilePanel === "inspector"} onClick={() => setMobilePanel(value => value === "inspector" ? null : "inspector")}>Inspect</button>
        <button className="ai-button" aria-expanded={aiOpen} aria-controls="ai-assistant-panel" onClick={() => setAiOpen(value => !value)}><Sparkles size={16} /> AI Board</button>
      </div>
    </header>
    {error && <div className="error-banner" role="alert"><span>{error}</span><button onClick={() => setError("")} aria-label="Dismiss error"><X size={16} /></button></div>}
    <section className="workspace">
      <aside id="project-media-panel" className={"media-panel " + (mobilePanel === "media" ? "mobile-panel-open" : "")}>
        <div className="panel-title"><span>PROJECT MEDIA</span><button onClick={importMedia} disabled={!project || busy}><Import size={15} /> Import</button></div>
        {!project ? <div className="empty-state"><FolderOpen size={28} /><b>Open a project first</b><p>Your media bin will appear here.</p></div> : <>
          <div className="media-count">{assets.length} media assets</div>
          <div className="asset-list">{assets.map(asset => <div className={"asset-row " + (selectedId === asset.id ? "selected" : "")} key={asset.id}>
            <button className="asset-select" onClick={() => setSelectedId(asset.id)}><span className="asset-icon"><Video size={17} /></span><span className="asset-copy"><b>{asset.name ?? "Untitled media"}</b><small>{asset.mediaStatus ?? "unresolved"}</small></span></button>
            <button className="add-clip" title="Add to timeline" onClick={() => void addToTimeline(asset)} disabled={busy}><Plus size={16} /></button>
          </div>)}</div>
          {assets.length === 0 && <div className="empty-state compact"><Import size={25} /><b>No media yet</b><p>Import video, audio or image files to link them to this project.</p><button onClick={importMedia}>Import media</button></div>}
          <div className="panel-foot">Files are linked, not copied. Original media stays in its selected location.</div>
        </>}
      </aside>

      <section className="editor-main">
        <div className="viewer-toolbar"><span><span className="live-dot" /> PROGRAM VIEWER</span><span>PREVIEW ENGINE NOT CONNECTED</span></div>
        <div className="viewer"><div className="viewer-frame"><div className="viewer-placeholder"><div className="play-orb"><Play size={23} fill="currentColor" /></div><b>Preview canvas</b><span>Media playback is a later engine milestone</span></div><small className="aspect-label">16:9</small></div></div>
        <div className="transport"><span>Frame {playheadFrame}</span><label>PLAYHEAD <input type="range" min="0" max={timelineFrames} value={playheadFrame} onChange={event => setPlayheadFrame(Number(event.target.value))} disabled={!project} /></label><span>{project ? project.config.fpsNum + "/" + project.config.fpsDen + " FPS" : "— FPS"}</span></div>
        <section className="timeline">
          <div className="timeline-head"><div><Layers3 size={17} /><b>Timeline</b><span className="sequence-tag">Sequence 01</span></div>
            <div className="timeline-actions">
              <label className="duration-setting">Clip frames <input type="number" min="1" max="1000000" value={clipDurationFrames} onChange={event => setClipDurationFrames(Math.min(1000000, Math.max(1, Math.floor(Number(event.target.value) || 1))))} /></label>
              <button type="button" aria-label="Zoom timeline out" title="Zoom out" onClick={() => setTimelineSeconds(value => Math.min(120, value + 5))} disabled={timelineSeconds >= 120}><Minus size={15} /></button>
              <span className="zoom-readout" aria-live="polite">{timelineSeconds}s</span>
              <button type="button" aria-label="Zoom timeline in" title="Zoom in" onClick={() => setTimelineSeconds(value => Math.max(5, value - 5))} disabled={timelineSeconds <= 5}><Plus size={15} /></button>
              <button type="button" aria-label="Undo (Ctrl+Z)" title="Undo (Ctrl+Z)" onClick={() => void history("undo")} disabled={!project || project.undoTarget === null || busy}><Undo2 size={16} /></button>
              <button type="button" aria-label="Redo (Ctrl+Shift+Z)" title="Redo (Ctrl+Shift+Z)" onClick={() => void history("redo")} disabled={!project || project.redoTarget === null || busy}><Redo2 size={16} /></button>
              <button onClick={addTrack} disabled={!project || busy}><Plus size={15} /> Track</button>
            </div>
          </div>
          <div className="ruler"><div className="track-gutter">TRACKS</div><div className="ruler-markers">{Array.from({ length: 7 }, (_, index) => <span key={index}>{Math.round(index * timelineSeconds / 6)}s</span>)}</div></div>
          <div className="timeline-body"><div className="track-names">
            {tracks.map((track, index) => <button type="button" className={"track-name track-name-button " + (selectedId === track.id ? "selected" : "")} key={track.id} onClick={() => setSelectedId(track.id)} aria-pressed={selectedId === track.id}><span>{index === 0 ? <Video size={14} /> : <Waves size={14} />}</span>{track.name ?? ("Track " + (index + 1))}</button>)}
            {!tracks.length && <div className="track-name muted">No tracks yet</div>}
          </div><div className="track-lanes">
            {tracks.map(track => <div className="track-lane" key={track.id} onDragOver={event => event.preventDefault()} onDrop={event => handleDrop(event, track.id)}>{clips.filter(clip => clip.parentId === track.id).map(renderClip)}</div>)}
            {!tracks.length && <div className="track-lane empty-lane">Create a track, then add media from the bin.</div>}
            <div className="playhead-line" style={{ left: ((playheadFrame / timelineFrames) * 100) + "%" }} />
          </div></div>
          <div className="timeline-footer"><span>{clips.length} clips · {tracks.length} tracks</span><span>Drag clips between tracks to move · Rust owns frame/tick conversion</span></div>
        </section>
      </section>

      <aside id="project-inspector-panel" className={"inspector " + (mobilePanel === "inspector" ? "mobile-panel-open" : "")}>
        <div className="panel-title"><span>INSPECTOR</span><Settings2 size={16} /></div>
        {!selected ? <div className="empty-state"><Layers3 size={25} /><b>Nothing selected</b><p>Select a media item or timeline clip to inspect it.</p></div> : selected.kind === "clip" ?
          <div className="inspector-content"><b>Clip properties</b>
            <label>Timeline start (frames)<input type="number" min="0" value={selected.startFrame ?? 0} onChange={event => setProject(current => current ? ({ ...current, entities: current.entities.map(item => item.id === selected.id ? { ...item, startFrame: Number(event.target.value) } : item) }) : current)} onBlur={() => { if (selected.parentId) void moveClip(selected, selected.parentId, selected.startFrame ?? 0); }} /></label>
            <label>Source in (frames)<input id="source-in-frame" type="number" min="0" defaultValue={selected.sourceInFrame ?? 0} key={selected.id + "-in-" + selected.sourceInFrame} /></label>
            <label>Source out (frames)<input id="source-out-frame" type="number" min="1" defaultValue={selected.sourceOutFrame ?? 125} key={selected.id + "-out-" + selected.sourceOutFrame} /></label>
            <button className="primary-wide" onClick={() => void applyTrim()} disabled={busy}>Apply trim</button>
            <button className="secondary-wide" onClick={() => void splitSelected()} disabled={busy || playheadFrame <= (selected.startFrame ?? 0) || playheadFrame >= (selected.startFrame ?? 0) + Math.max(1, (selected.sourceOutFrame ?? 0) - (selected.sourceInFrame ?? 0))}><Scissors size={15} /> Split at playhead</button>
            <button className="danger-wide" onClick={() => void deleteSelectedClip()} disabled={busy}>Delete clip</button>
            <small>Edits are committed through the Rust journal and can be undone.</small>
          </div> : selected.kind === "track" ?
          <div className="inspector-content"><b>Track properties</b>
            <label>Track name<input id="track-name" type="text" maxLength={200} defaultValue={selected.name ?? ""} key={selected.id + "-" + selected.name} /></label>
            <button className="primary-wide" onClick={() => void renameSelectedTrack()} disabled={busy}>Rename track</button>
          </div> : <div className="inspector-content"><b>Media asset</b><p>{selected.name ?? selected.id}</p><span className={"status-pill " + selected.mediaStatus}>{selected.mediaStatus ?? "unresolved"}</span><button className="primary-wide" onClick={() => void relinkSelectedAsset()} disabled={busy}>Relink media file</button></div>}
      </aside>
    </section>
    <footer className="statusbar"><span className={project ? "status-dot good" : "status-dot"} /> <span role="status" aria-live="polite">{notice}</span><span className="status-right">{project ? "LOCAL PROJECT · SQLITE AUTHORITATIVE" : "NO PROJECT"}{busy ? " · WORKING…" : ""}</span></footer>
    {aiOpen && <div className="ai-panel" id="ai-assistant-panel" role="region" aria-label="AI assistant panel"><div><Sparkles size={17} /><b>AI Assistant</b><button onClick={() => setAiOpen(false)} aria-label="Close AI panel"><X size={16} /></button></div><h3>AI planning is not connected yet</h3><p>This milestone connects the editor UI to the local Rust project core. AI edit planning comes after media and timeline foundations.</p></div>}
  </main>;
}
export default App;
