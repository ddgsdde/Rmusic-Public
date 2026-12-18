import {Component,type ErrorInfo,type ReactNode} from "react";

type Props = {
  children: ReactNode;
  resetKey?: string;
  onHome?: () => void;
};

type State = {
  failed: boolean;
  message: string;
  resetKey?: string;
};

export class ErrorBoundary extends Component<Props, State> {
  state: State = { failed: false, message: "", resetKey: undefined };

  static getDerivedStateFromError(error: unknown): Partial<State> {
    const message = error instanceof Error ? error.message : String(error || "未知界面错误");
    return { failed: true, message };
  }

  static getDerivedStateFromProps(props: Props, state: State): Partial<State> | null {
    if (state.failed && props.resetKey !== undefined && props.resetKey !== state.resetKey) {
      return { failed: false, message: "", resetKey: props.resetKey };
    }
    if (props.resetKey !== state.resetKey) {
      return { resetKey: props.resetKey };
    }
    return null;
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    console.error("R-Music UI boundary caught error:", error, info.componentStack);
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <div className="loading-screen error-fallback-card" role="alert">
        <h1>页面暂时无法显示</h1>
        <p>核心里的曲库、歌单和播放队列均已保留，可重试显示或返回首页继续。</p>
        {this.state.message && (
          <details className="error-fallback-detail">
            <summary>查看异常原因</summary>
            <code>{this.state.message}</code>
          </details>
        )}
        <div className="error-fallback-actions">
          <button type="button" onClick={() => this.setState({ failed: false, message: "" })}>
            重试显示
          </button>
          {this.props.onHome && (
            <button
              type="button"
              onClick={() => {
                this.setState({ failed: false, message: "" });
                this.props.onHome?.();
              }}
            >
              返回首页
            </button>
          )}
          <button type="button" className="primary" onClick={() => window.location.reload()}>
            重新加载
          </button>
        </div>
      </div>
    );
  }
}
