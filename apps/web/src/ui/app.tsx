import { useEffect, useState } from 'react';
import { library } from '../lib/library';
import { uploads } from '../lib/uploads';
import { ServerAdmin } from './admin';
import { ConnectModal } from './connect';
import { Detail } from './detail';
import { FixMatch } from './fixmatch';
import { Organize } from './organize';
import { Player } from './player';
import { useRoute } from './router';
import { Sidebar, TopBar } from './shell';
import { ui } from './ui';
import { DropOverlay, UploadDrawer, takeFiles } from './upload';
import { Browse, Categories, Home, Search, Welcome } from './views';

/** A drag of files anywhere on the window shows the drop target; dropping stages the videos. */
function useWindowDrop(): boolean {
  const [over, setOver] = useState(false);
  useEffect(() => {
    let depth = 0;
    const files = (e: DragEvent) => e.dataTransfer?.types.includes('Files') ?? false;
    const enter = (e: DragEvent) => {
      if (!files(e)) return;
      e.preventDefault();
      depth++;
      setOver(true);
    };
    const leave = (e: DragEvent) => {
      if (!files(e)) return;
      depth = Math.max(0, depth - 1);
      if (!depth) setOver(false);
    };
    const overHandler = (e: DragEvent) => {
      if (!files(e)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
    };
    const drop = (e: DragEvent) => {
      if (!files(e)) return;
      e.preventDefault();
      depth = 0;
      setOver(false);
      takeFiles([...(e.dataTransfer?.files ?? [])]);
    };
    window.addEventListener('dragenter', enter);
    window.addEventListener('dragleave', leave);
    window.addEventListener('dragover', overHandler);
    window.addEventListener('drop', drop);
    return () => {
      window.removeEventListener('dragenter', enter);
      window.removeEventListener('dragleave', leave);
      window.removeEventListener('dragover', overHandler);
      window.removeEventListener('drop', drop);
    };
  }, []);
  return over;
}

function Page({ route }: { route: string[] }) {
  const { media, servers, ready } = library.use();
  const [page, arg] = route;
  if (ready && !servers.length && page !== 'admin') return <Welcome />;
  switch (page) {
    case undefined:
      return <Home />;
    case 'movies':
      return <Browse key="movies" title="Movies" items={media.filter((m) => m.kind === 'movie')} />;
    case 'tv':
      return <Browse key="tv" title="TV Shows" items={media.filter((m) => m.kind === 'tv')} />;
    case 'categories':
      return <Categories />;
    case 'category':
      return <Browse key={`c:${arg}`} title={arg ?? ''} items={media.filter((m) => m.category === arg || m.tags.includes(arg ?? ''))} />;
    case 'organize':
      return <Organize />;
    case 'search':
      return <Search />;
    case 'server': {
      const server = servers.find((s) => s.key === arg);
      return (
        <Browse
          key={`s:${arg}`}
          title={server?.name ?? 'Server'}
          items={media.filter((m) => m.servers.includes(arg ?? ''))}
          empty="Nothing on this server yet, or it hasn't answered."
        />
      );
    }
    case 'admin':
      return <ServerAdmin key={arg} serverKey={arg ?? ''} />;
    case 'm':
      return <Detail key={arg} id={arg ?? ''} />;
    default:
      return <Home />;
  }
}

export function App() {
  const route = useRoute();
  const { modal, playing, toasts } = ui.use();
  const { open } = uploads.use();
  const dragging = useWindowDrop();
  return (
    <div className="app">
      <Sidebar route={route} />
      <main className="main">
        <TopBar />
        <div className="content">
          <Page route={route} />
        </div>
      </main>
      {open && <UploadDrawer />}
      {modal?.kind === 'connect' && <ConnectModal />}
      {modal?.kind === 'fix' && <FixMatch key={modal.media + (modal.title ?? '')} mediaId={modal.media} titleKey={modal.title} />}
      {playing && <Player key={playing} titleKey={playing} />}
      {dragging && <DropOverlay />}
      <div className="toasts" aria-live="polite">
        {toasts.map((t) => (
          <div key={t.id} className={`toast ${t.bad ? 'bad' : ''}`}>
            {t.text}
          </div>
        ))}
      </div>
    </div>
  );
}
