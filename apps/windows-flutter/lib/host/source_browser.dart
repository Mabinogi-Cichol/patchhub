import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:ui' show Size;

import 'package:webview_flutter_windows/webview_flutter_windows.dart';

import 'protocol_models.dart';

abstract interface class SourceBrowserSession {
  Future<Map<String, dynamic>> request(Map<String, dynamic> request);
  Future<void> close();
}

class WebViewSourceBrowser implements SourceBrowserSession {
  WebViewSourceBrowser(this.stateDirectory, this.cancelled);
  final String stateDirectory;
  final Future<void> cancelled;
  final _controller = WebviewController();
  late final Future<void> _ready = _initialize();
  bool _started = false;

  Future<void> _initialize() async {
    _started = true;
    final profile = await Directory('$stateDirectory/source-browser').create(recursive: true);
    await WebviewController.initializeEnvironment(userDataPath: profile.path);
    await _controller.initialize();
    await _controller.setSize(const Size(1280, 800));
    await _controller.setPopupWindowPolicy(WebviewPopupWindowPolicy.deny);
  }

  Uri _requireUrl(String value, List<String> hosts) {
    final url = Uri.tryParse(value);
    if (url == null || url.scheme != 'https' || url.userInfo.isNotEmpty || url.port != 443 || !hosts.contains(url.host)) {
      throw const CoreError('source_browser_origin_changed');
    }
    return url;
  }

  @override
  Future<Map<String, dynamic>> request(Map<String, dynamic> request) async {
    final url = request['url'] as String;
    final method = request['method'] as String;
    final hosts = (request['page_hosts'] as List).cast<String>();
    final parsed = _requireUrl(url, hosts);
    final cancellation = cancelled.then<Never>((_) => throw const CoreError('task_cancelled'));
    await Future.any([_ready, cancellation]);
    final result = Completer<Map<String, dynamic>>();
    final requestToken = DateTime.now().microsecondsSinceEpoch.toString();
    final token = jsonEncode(requestToken);

    Future<void> execute(String action) async {
      try {
        await _controller.executeScript(
          '(async()=>{try{const value=await($action);window.chrome.webview.postMessage({token:$token,value});}'
          'catch(_){window.chrome.webview.postMessage({token:$token,error:true});}})()',
        );
      } catch (f) {
        if (!result.isCompleted) result.completeError(f);
      }
    }

    final messages = _controller.webMessage.listen((v) {
      if (result.isCompleted || v is! Map || v['token'] != requestToken) return;
      if (v['error'] == true) {
        result.completeError(const CoreError('source_browser_load_failed'));
      } else if (v['value'] case final Map payload) {
        result.complete(Map<String, dynamic>.from(payload));
      }
    });
    final origins = _controller.url.listen((v) {
      if (v == 'about:blank' || result.isCompleted) return;
      try {
        _requireUrl(v, hosts);
      } catch (f) {
        result.completeError(f);
        unawaited(_controller.stop());
      }
    });
    StreamSubscription<dynamic>? loading;
    Object? navigationError;
    final errors = _controller.onLoadError.listen((e) => navigationError = e);
    final snapshot =
        '(()=>{if(!${jsonEncode(hosts)}.includes(location.hostname)||location.protocol!=="https:"||location.port)throw Error("origin");'
        'if(document.readyState!=="complete")return null;'
        'const s=document.documentElement.cloneNode(true),live=document.querySelectorAll("input");'
        's.querySelectorAll("input").forEach((el,i)=>el.setAttribute("value",live[i].value));'
        'const nav=performance.getEntriesByType("navigation")[0];'
        'return {response_url:location.href,status:nav?.responseStatus,text:s.outerHTML};})()';
    try {
      switch (method) {
        case 'GET' || 'SNAPSHOT':
          loading = _controller.loadingState.listen((state) {
            if (state == LoadingState.navigationCompleted && !result.isCompleted) unawaited(execute(snapshot));
          });
          if (method == 'GET') {
            await _controller.loadUrl(url);
          } else {
            unawaited(execute(snapshot));
          }
        case 'POST':
          unawaited(execute(
            '(async()=>{const d=new URL(${jsonEncode(parsed.toString())});if(d.origin!==location.origin)throw Error("origin");'
            'const r=await fetch(d,{method:"POST",body:${jsonEncode(request['body'])},'
            'headers:{"Content-Type":${jsonEncode(request['content_type'])}},credentials:"same-origin",mode:"same-origin",redirect:"error"});'
            'return {response_url:r.url,status:r.status,text:await r.text()};})()',
          ));
        case 'CLICK':
          unawaited(execute(
            '(()=>{if(location.href!==${jsonEncode(parsed.toString())})throw Error("origin");'
            'const t=document.querySelector(${jsonEncode(request['body'])});if(!(t instanceof HTMLElement))throw Error("target");'
            't.click();return $snapshot;})()',
          ));
        default:
          throw const CoreError('invalid_browser_request');
      }
      final data = await Future.any([result.future, cancellation]);
      _requireUrl(data['response_url'] as String, hosts);
      final status = data['status'];
      if (status is! int || status < 100 || status > 599 || (navigationError != null && status < 400)) {
        throw CoreError('source_browser_load_failed', navigationError?.toString());
      }
      return {...data, 'url': url, 'method': method, 'body': request['body']};
    } finally {
      await origins.cancel();
      await messages.cancel();
      await errors.cancel();
      await loading?.cancel();
    }
  }

  @override
  Future<void> close() async {
    if (_started) await _controller.dispose();
  }
}
