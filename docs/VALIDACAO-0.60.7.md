# Clodagy 0.60.7

A troca de perfil prepara um resumo da tarefa e mostra a origem dos dados. Se o ai-memory estiver indisponível, o Clodagy usa o histórico local. **Compartilhar e continuar** envia o contexto ao perfil escolhido. **Personalizar** permite editar os trechos e revisar o envio completo. Depois de uma transferência, o resumo automático respeita o texto aprovado e as mensagens posteriores.

Os pacotes Linux x86-64 incluem o ai-memory 3.7.8 e os avisos das 381 dependências de execução identificadas para essa plataforma. O arquivo oficial foi conferido pelo SHA-256 `e15a74390bef0dacad5c80715d3d32dcdbd2c63eb864e1adb34dc148b67147c5`.

## Como testar

1. Abra uma tarefa com histórico e escolha outro perfil pelo seletor ou por **Ctrl+Alt+G**.
2. Confira o destino, a origem do resumo e os trechos sugeridos. Cancele e confirme que a tarefa permanece no perfil original.
3. Reabra a janela e escolha **Personalizar** para revisar o texto, ou **Compartilhar e continuar** para retomar diretamente.
4. Confira se a conversa permanece na mesma tarefa e pasta.

## Validação local

Passaram 585 testes Rust, incluindo a recuperação após reinício e o isolamento de tarefas com o ai-memory real. Dois testes exclusivos de tmux ficaram fora da execução por ausência do programa.
