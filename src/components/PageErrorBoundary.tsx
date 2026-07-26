import { Component, type ErrorInfo, type ReactNode } from "react";
import { ArrowLeft, CircleAlert, RefreshCcw } from "lucide-react";
import { Button } from "./Button";

interface PageErrorBoundaryProps {
  resetKey: string;
  title: string;
  detail: string;
  backLabel: string;
  retryLabel: string;
  onBack: () => void;
  children: ReactNode;
}

interface PageErrorBoundaryState {
  error: Error | null;
}

export class PageErrorBoundary extends Component<
  PageErrorBoundaryProps,
  PageErrorBoundaryState
> {
  state: PageErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): PageErrorBoundaryState {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Active page render failed", error, info.componentStack);
  }

  componentDidUpdate(previousProps: PageErrorBoundaryProps) {
    if (
      previousProps.resetKey !== this.props.resetKey &&
      this.state.error !== null
    ) {
      this.setState({ error: null });
    }
  }

  private retry = () => {
    this.setState({ error: null });
  };

  render() {
    if (this.state.error) {
      return (
        <section className="page-error" role="alert">
          <span className="page-error-icon">
            <CircleAlert size={22} />
          </span>
          <h2>{this.props.title}</h2>
          <p>{this.props.detail}</p>
          <div className="page-error-actions">
            <Button onClick={this.props.onBack}>
              <ArrowLeft size={15} />
              {this.props.backLabel}
            </Button>
            <Button variant="primary" onClick={this.retry}>
              <RefreshCcw size={15} />
              {this.props.retryLabel}
            </Button>
          </div>
        </section>
      );
    }

    return this.props.children;
  }
}
