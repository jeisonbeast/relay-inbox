import { Component } from "react";
import type { ErrorInfo, ReactNode } from "react";

interface State {
  error: Error | null;
}

/**
 * The last line of defence: if something on screen throws, show what happened and a way
 * back instead of an empty window. Mail is on the server and in the local cache, so
 * reloading loses nothing.
 */
export class ErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Relay Inbox hit an error", error, info.componentStack);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <div className="crash">
        <h1>Something went wrong</h1>
        <p>Relay Inbox ran into a problem showing this screen. Your mail and settings are safe.</p>
        <pre>{error.message || String(error)}</pre>
        <div className="crash-actions">
          <button type="button" className="btn primary" onClick={() => window.location.reload()}>Reload</button>
          <button type="button" className="btn" onClick={() => this.setState({ error: null })}>Try to continue</button>
        </div>
        <small>If it keeps happening, report it at github.com/jeisonbeast/relay-inbox/issues with the text in the box above.</small>
      </div>
    );
  }
}
