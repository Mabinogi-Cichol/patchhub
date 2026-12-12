import 'package:flutter/foundation.dart';

import '../host/core_client.dart';

class CacheBucket {
  CacheBucket({required this.statusMethod, required this.cleanupMethod, this.onCleaned});
  final String statusMethod, cleanupMethod;
  final VoidCallback? onCleaned;
  Map<String, dynamic>? inventory, result;
  Object? inventoryError, cleanupError;
  bool loading = false, cleaning = false;
}

class CacheModel extends ChangeNotifier {
  CacheModel(this.client, {VoidCallback? onGameCacheCleaned})
    : download = CacheBucket(statusMethod: 'cache_status', cleanupMethod: 'cleanup_cache'),
      game = CacheBucket(
        statusMethod: 'game_cache_status',
        cleanupMethod: 'cleanup_game_cache',
        onCleaned: onGameCacheCleaned,
      );
  final CoreClient client;
  final CacheBucket download, game;

  Future<void> refresh() => _refresh(download);
  Future<void> cleanup() => _cleanup(download);
  Future<void> refreshGame() => _refresh(game);
  Future<void> cleanupGame() => _cleanup(game);

  Future<void> _refresh(CacheBucket b) async {
    if (b.loading || b.cleaning) return;
    b.loading = true;
    b.inventoryError = null;
    notifyListeners();
    try {
      b.inventory = await client.call(b.statusMethod) as Map<String, dynamic>;
    } catch (e) {
      b.inventoryError = e;
    } finally {
      b.loading = false;
      notifyListeners();
    }
  }

  Future<void> _cleanup(CacheBucket b) async {
    if (b.cleaning || b.loading) return;
    b.cleaning = true;
    b.cleanupError = null;
    b.result = null;
    notifyListeners();
    try {
      b.result = await client.call(b.cleanupMethod) as Map<String, dynamic>;
      b.onCleaned?.call();
    } catch (e) {
      b.cleanupError = e;
    } finally {
      b.cleaning = false;
      await _refresh(b);
    }
  }
}
