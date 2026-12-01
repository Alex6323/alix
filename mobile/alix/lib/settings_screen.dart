import 'package:flutter/material.dart';

/// Each row opens its own sheet or dialog over this page; the picker below
/// owns all the state.
class SettingsScreen extends StatelessWidget {
  const SettingsScreen({
    super.key,
    required this.onConnectedDevices,
    required this.onAbout,
  });

  final VoidCallback onConnectedDevices;
  final VoidCallback onAbout;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: const Text('Settings')),
      body: SafeArea(
        child: ListView(
          padding: const EdgeInsets.symmetric(vertical: 8),
          children: [
            ListTile(
              leading: const Icon(Icons.devices),
              title: const Text('Connected devices'),
              onTap: onConnectedDevices,
            ),
            ListTile(
              leading: const Icon(Icons.info_outline),
              title: const Text('About'),
              onTap: onAbout,
            ),
          ],
        ),
      ),
    );
  }
}
