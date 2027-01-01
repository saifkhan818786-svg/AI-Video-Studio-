import { useState } from "react";
import {
  Activity, AudioLines, Bell, ChevronDown, ChevronRight, CircleHelp,
  Clapperboard, Command, Film, FolderOpen, Grid2X2, Headphones,
  Layers3, LayoutPanelLeft, ListFilter, Maximize2, MessageSquare,
  MoreHorizontal, PanelRightClose, Play, Plus, Search, Settings2,
  SlidersHorizontal, Sparkles, Video, WandSparkles, Waves, X
} from "lucide-react";

type Panel = "media" | "inspector";
const tracks = [
  { name: "V1  ·  Video", color: "video", clips: [{ left: "4%", width: "31%", label: "Opening shot" }, { left: "38%", width: "25%", label: "B-roll 01" }] },
  { name: "V2  ·  Overlay", color: "overlay", clips: [{ left: "38%", width: "25%", label: "Title overlay" }] },
  { name: "A1  ·  Audio", color: "audio", clips: [{ left: "4%", width: "59%", label: "Music track" }] }
];

function App() {
  const [chatOpen, setChatOpen] = useState(false);
  const [activePanel, setActivePanel] = useState<Panel>("media");
  const [selectedTool, setSelectedTool] = useState("select");
  const [projectName, setProjectName] = useState("Untitled Project");
  const [renaming, setRenaming] = useState(false);
  const [notice, setNotice] = useState("Preview engine not connected yet");
  const [playhead, setPlayhead] = useState(24);

  const announce = (message: string) => setNotice(message);

  return (
    <main className="app-shell">
      <header className="topbar">
        <div className="brand"><div className="brand-mark"><Clapperboard size={19} /></div><span>AI VIDEO <b>STUDIO</b></span><span className="version">V1 · PREVIEW</span></div>
        <div className="project-title">
          {renaming ? <input autoFocus value={projectName} onChange={e => setProjectName(e.target.value)} onBlur={() => setRenaming(false)} onKeyDown={e => e.key === "Enter" && setRenaming(false)} /> : <button className="project-name" onClick={() => setRenaming(true)}>{projectName}<ChevronDown size={14} /></button>}
          <span className="save-state"><span className="status-dot" /> Local workspace · Not saved</span>
        </div>
        <div className="top-actions">
          <button className="icon-button" aria-label="Notifications" onClick={() => announce("No notifications")}><Bell size={17} /></button>
          <button className="icon-button" aria-label="Settings unavailable" onClick={() => announce("Project settings will be connected to the Rust core")}><Settings2 size={17} /></button>
          <button className="help-button" onClick={() => announce("Help and keyboard shortcuts are coming soon")}><CircleHelp size={16} /><span>Help</span></button>
          <button className="export-button" disabled title="Export will be enabled when the render engine is implemented"><Video size={15} /> Export <span className="soon">SOON</span></button>
        </div>
      </header>

      <section className="workspace">
        <aside className="tool-rail" aria-label="Editor tools">
          <button className={selectedTool === "select" ? "rail-tool active" : "rail-tool"} aria-label="Select tool" onClick={() => setSelectedTool("select")}><Command size={18} /><small>V</small></button>
          <button className={selectedTool === "split" ? "rail-tool active" : "rail-tool"} aria-label="Split tool unavailable" onClick={() => { setSelectedTool("split"); announce("Split tool is a placeholder until timeline commands are connected"); }}><SlidersHorizontal size={18} /><small>B</small></button>
          <button className="rail-tool disabled" aria-label="Text tool unavailable" onClick={() => announce("Text tool is not implemented yet")}><span className="text-tool">T</span></button>
          <button className="rail-tool disabled" aria-label="Audio tool unavailable" onClick={() => announce("Audio tools are not implemented yet")}><AudioLines size={18} /></button>
          <div className="rail-spacer" />
          <button className="rail-tool" aria-label="Toggle media panel" onClick={() => setActivePanel("media")}><FolderOpen size={18} /></button>
          <button className="rail-tool" aria-label="Toggle inspector panel" onClick={() => setActivePanel("inspector")}><LayoutPanelLeft size={18} /></button>
        </aside>

        <aside className="media-panel">
          <div className="panel-heading"><div className="panel-tabs"><button className={activePanel === "media" ? "panel-tab selected" : "panel-tab"} onClick={() => setActivePanel("media")}>Media</button><button className={activePanel === "inspector" ? "panel-tab selected" : "panel-tab"} onClick={() => setActivePanel("inspector")}>Inspector</button></div><button className="icon-button tiny" aria-label="Panel options" onClick={() => announce("Panel options")}><MoreHorizontal size={17} /></button></div>
          {activePanel === "media" ? <>
            <div className="panel-subhead"><span>PROJECT MEDIA</span><button className="icon-button tiny" aria-label="Filter media" onClick={() => announce("Media filters will be available after media indexing is implemented")}><ListFilter size={15} /></button></div>
            <div className="search-box"><Search size={14} /><input aria-label="Search media" placeholder="Search files..." disabled /><span className="shortcut">⌘ K</span></div>
            <div className="folder-row"><ChevronDown size={14} /><FolderOpen size={15} /><span>All media</span><span className="count">0</span></div>
            <div className="empty-media"><div className="empty-icon"><Film size={23} /></div><strong>Your media lives here</strong><p>Import video, audio and image files to start building your edit.</p><button className="outline-button" disabled title="Media import will be connected to Rust SafeFs and media probing"><Plus size={15} /> Import media <span className="soon">SOON</span></button><span className="hint">MP4 · MOV · WAV · MP3 · PNG</span></div>
            <div className="storage-note"><span className="status-dot muted" /> Media scanning not connected</div>
          </> : <div className="inspector-empty"><SlidersHorizontal size={22} /><strong>Nothing selected</strong><p>Select a clip or media item to inspect its properties.</p></div>}
        </aside>

        <section className="center-stage">
          <div className="stage-toolbar"><div className="stage-label"><span className="live-dot" /> VIEWER <span className="muted-label">·</span> <span className="muted-label">SOURCE</span></div><div className="stage-actions"><span className="resolution">FIT</span><span className="resolution">100%</span><button className="icon-button tiny" aria-label="Maximize preview" onClick={() => announce("Preview maximize is not available in this shell")}><Maximize2 size={15} /></button></div></div>
          <div className="viewer">
            <div className="viewer-frame"><div className="viewer-grid" /><div className="viewer-placeholder"><div className="play-orb"><Play size={22} fill="currentColor" /></div><strong>Preview canvas</strong><span>Your video preview will appear here</span><small>PLAYBACK ENGINE · NOT CONNECTED</small></div><div className="viewer-corner">16:9</div></div>
          </div>
          <div className="transport">
            <div className="timecode"><span>00:00:00:00</span><i>/</i><span className="dim-time">00:00:12:00</span></div>
            <div className="transport-buttons"><button aria-label="Previous frame" disabled>◂</button><button className="play-button" aria-label="Play unavailable" disabled><Play size={15} fill="currentColor" /></button><button aria-label="Next frame" disabled>▸</button></div>
            <div className="transport-right"><span>25 FPS</span><button className="icon-button tiny" aria-label="Audio monitoring unavailable" disabled><Headphones size={15} /></button></div>
          </div>
          <div className="timeline-section">
            <div className="timeline-header"><div className="timeline-title"><Layers3 size={16} /><b>Timeline</b><span className="sequence-pill">Sequence 01</span></div><div className="timeline-tools"><button className="icon-button tiny" aria-label="Add track unavailable" disabled><Plus size={16} /></button><button className="icon-button tiny" aria-label="Timeline settings" onClick={() => announce("Timeline settings are not connected yet")}><Settings2 size={15} /></button><button className="icon-button tiny" aria-label="Timeline options" onClick={() => announce("Timeline options")}><MoreHorizontal size={16} /></button></div></div>
            <div className="timeline-ruler"><div className="track-gutter-label">TRACKS</div><div className="ruler-scale">{["00:00","00:02","00:04","00:06","00:08","00:10","00:12"].map(t => <span key={t}>{t}</span>)}</div></div>
            <div className="tracks-area">
              <div className="track-labels">{tracks.map(track => <div className="track-label" key={track.name}><span className="track-icon">{track.color === "audio" ? <Waves size={14} /> : <Film size={14} />}</span>{track.name}<button aria-label={track.name + " options"} onClick={() => announce("Track controls are not wired yet")}><MoreHorizontal size={14} /></button></div>)}</div>
              <div className="track-lanes">{tracks.map(track => <div className="track-lane" key={track.name}>{track.clips.map(clip => <div key={clip.label} className={"clip-block " + track.color} style={{ left: clip.left, width: clip.width }}><span>{clip.label}</span>{track.color === "audio" && <div className="waveform">{Array.from({length:34},(_,i)=><i key={i} style={{height: (5 + ((i*17+9)%19)) + "px"}} />)}</div>}</div>)}</div>)}<div className="playhead" style={{left: playhead + "%"}}><div className="playhead-cap" /></div><input className="playhead-range" type="range" min="4" max="96" value={playhead} aria-label="Timeline playhead position" onChange={e => setPlayhead(Number(e.target.value))} /></div>
            </div>
            <div className="timeline-footer"><span><span className="status-dot muted" /> Demo layout · Editing disabled</span><span>Zoom <button onClick={() => announce("Timeline zoom is a visual placeholder")}>−</button><button onClick={() => announce("Timeline zoom is a visual placeholder")}>＋</button></span></div>
          </div>
        </section>

        {chatOpen && <aside className="ai-panel"><div className="ai-heading"><div className="ai-title"><div className="ai-spark"><Sparkles size={15} /></div><div><b>AI Assistant</b><small>Creative co-pilot · Preview</small></div></div><button className="icon-button tiny" aria-label="Close AI assistant" onClick={() => setChatOpen(false)}><X size={17} /></button></div><div className="ai-welcome"><div className="welcome-icon"><WandSparkles size={22} /></div><h3>What are we creating?</h3><p>Describe an edit in plain language. Your ideas will become reviewable edit suggestions.</p></div><div className="suggestion-list"><span className="eyebrow">TRY ASKING</span>{["Find the best moments in my footage","Create a clean intro with titles","Suggest a faster, more dynamic cut"].map(item => <button key={item} onClick={() => announce("AI planning is not connected yet: " + item)}>{item}<ChevronRight size={14} /></button>)}</div><div className="ai-disabled-note"><Sparkles size={14} /> AI planner is not connected yet. No video is uploaded or processed.</div><div className="chat-input"><input disabled placeholder="Describe your edit..." aria-label="Describe your edit" /><button disabled aria-label="Send prompt"><Plus size={17} /></button></div></aside>}
      </section>

      <footer className="statusbar"><div><span className="status-dot muted" /> {notice}</div><div><span>LOCAL-FIRST</span><span className="status-divider">|</span><span>CORE NOT CONNECTED</span><span className="status-divider">|</span><span>V1 UI SHELL</span></div></footer>
      <button className={chatOpen ? "ai-fab active" : "ai-fab"} onClick={() => setChatOpen(!chatOpen)} aria-label={chatOpen ? "Close AI assistant" : "Open AI assistant"}><Sparkles size={17} /> <span>AI Assistant</span></button>
    </main>
  );
}

export default App;
