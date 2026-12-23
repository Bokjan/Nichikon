import { Message } from './Message';

export function NotFoundPage() {
  return (
    <Message
      title="ページが見つかりません"
      text="アドレスが間違っているか、ページがなくなった可能性があります。"
      action={{ label: '最初の画面へ', run: '/' }}
    />
  );
}

/**
 * Does not say whether the home exists, because the server does not either.
 */
export function SiteNotFoundPage() {
  return (
    <Message
      title="家が見つかりません"
      text="アドレスが間違っているか、共有が解除された可能性があります。"
      action={{ label: '最初の画面へ', run: '/' }}
    />
  );
}
