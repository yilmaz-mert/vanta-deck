import { Component, type ReactNode } from "react";

interface Props {
  /** Shown in place of the children; `retry` draws them anew. */
  fallback: (retry: () => void) => ReactNode;
  /** Once per failure. */
  onError: (error: unknown) => void;
  children: ReactNode;
}

/**
 * Keeps an error thrown while its children are drawn to itself: without one
 * React takes the whole window's interface off the screen. (A class: React
 * has no hook for this.) Errors in event handlers and promises do not come here.
 */
export class ErrorBoundary extends Component<Props, { failed: boolean }> {
  override state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  override componentDidCatch(error: unknown) {
    this.props.onError(error);
  }

  override render() {
    return this.state.failed ? this.props.fallback(() => this.setState({ failed: false })) : this.props.children;
  }
}
