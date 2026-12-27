import { Component, type ReactNode } from 'react';
import { Message } from './Message';

interface Props {
  /** The error is over once this changes: another screen may well work. */
  address?: string;
  /** What to show instead, for a part of a screen that the rest can do without. */
  fallback?: ReactNode;
  onError?: () => void;
  children: ReactNode;
}

/**
 * Shows a message in place of a screen that fails because of a mistake in this program. Without it,
 * React would remove everything, including the navigation.
 */
export class ErrorBoundary extends Component<Props, { hasFailed: boolean }> {
  override state = { hasFailed: false };

  static getDerivedStateFromError() {
    return { hasFailed: true };
  }

  override componentDidCatch() {
    this.props.onError?.();
  }

  override componentDidUpdate({ address }: Props) {
    if (this.state.hasFailed && address !== this.props.address) this.setState({ hasFailed: false });
  }

  override render() {
    if (!this.state.hasFailed) return this.props.children;
    if (this.props.fallback !== undefined) return this.props.fallback;
    return (
      <Message
        title="表示中に問題が発生しました"
        text="再読み込みしても直らない場合は、管理者に連絡してください。"
        action={{ label: '再読み込み', run: () => window.location.reload() }}
      />
    );
  }
}
