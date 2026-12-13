{{--
    Shared frame for SEO Check e-mails. Table layout and inline styles, because
    e-mail apps ignore most CSS; the logo is a hosted PNG (no SVG in Gmail or
    Outlook) on white, so it stays visible when an app forces dark mode.
    Everything printed here is escaped with {{ }}.
--}}
<!doctype html>
<html lang="en" xmlns="http://www.w3.org/1999/xhtml">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <meta name="x-apple-disable-message-reformatting">
    <meta name="color-scheme" content="light">
    <meta name="supported-color-schemes" content="light">
    <title>{{ $subject }}</title>
    <style>
        a { color: #9a4f00; }
        @media (max-width: 620px) {
            .card { width: 100% !important; border-radius: 0 !important; }
            .px { padding-left: 22px !important; padding-right: 22px !important; }
            .stack, .stack tbody, .stack tr, .stack td { display: block !important; width: 100% !important; }
            .stack td.btn-cell { padding: 0 0 10px !important; }
            .h1 { font-size: 24px !important; line-height: 30px !important; }
            .dt, .dd { display: block !important; width: auto !important; }
            .dt { padding: 12px 18px 0 !important; }
            .dd { padding: 2px 18px 0 !important; }
        }
    </style>
</head>
<body style="margin:0;padding:0;background:#f3f1ec;-webkit-text-size-adjust:100%;">
<div style="display:none;max-height:0;max-width:0;overflow:hidden;opacity:0;mso-hide:all;">{{ $preheader }}&#8203;&nbsp;&#8203;&nbsp;&#8203;&nbsp;&#8203;&nbsp;&#8203;&nbsp;&#8203;&nbsp;&#8203;&nbsp;&#8203;&nbsp;</div>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="background:#f3f1ec;">
    <tr>
        <td align="center" style="padding:32px 12px;">
            <table role="presentation" class="card" width="600" cellpadding="0" cellspacing="0" border="0" style="width:600px;max-width:600px;background:#ffffff;border:1px solid #e4dfd6;border-radius:14px;overflow:hidden;">
                <tr><td style="height:4px;line-height:4px;font-size:0;background:{{ $brand['accent'] }};">&nbsp;</td></tr>
                <tr>
                    <td class="px" style="padding:26px 36px 22px;background:#ffffff;border-bottom:1px solid #eeeae3;">
                        <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0">
                            <tr>
                                <td style="vertical-align:middle;">
                                    <a href="{{ $brand['url'] }}" style="text-decoration:none;"><img src="{{ $brand['logo'] }}" width="212" height="30" alt="{{ $brand['name'] }}" style="display:block;width:212px;height:auto;border:0;outline:none;"></a>
                                </td>
                                <td align="right" style="vertical-align:middle;font-family:{{ $font }};font-size:12px;line-height:16px;font-weight:600;color:#6b6e74;white-space:nowrap;">SEO Check</td>
                            </tr>
                        </table>
                    </td>
                </tr>
                @yield('body')
                <tr>
                    <td class="px" style="padding:22px 36px 26px;background:#faf8f4;border-top:1px solid #eeeae3;font-family:{{ $font }};font-size:12px;line-height:19px;color:#6b6e74;">
                        @yield('footer')
                    </td>
                </tr>
            </table>
            <p style="margin:18px 0 0;font-family:{{ $font }};font-size:11px;line-height:17px;color:#8a8c90;">
                &copy; {{ $year }} {{ $brand['name'] }} &middot; <a href="{{ $brand['url'] }}" style="color:#8a8c90;text-decoration:underline;">{{ $brand['url_label'] }}</a>
            </p>
        </td>
    </tr>
</table>
</body>
</html>
