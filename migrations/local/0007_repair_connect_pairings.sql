-- Schema 7: forget paired devices. Pairing under nimbus-connect/1 sent the code to whoever answered for the other
-- device's name on the network, so an existing pin may belong to someone else. Devices have to be paired again.
DELETE FROM connect_paired_devices;
