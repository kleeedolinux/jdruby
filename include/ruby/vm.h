#ifndef RUBY_VM_H
#define RUBY_VM_H 1
/* ruby/vm.h: the VM handle type and the at-exit hook (jdruby-capi runs the hooks
   when the process exits, in reverse registration order, like ruby_vm_destruct). */
#include "ruby/ruby.h"
#ifdef __cplusplus
extern "C" {
#endif
typedef struct rb_vm_struct ruby_vm_t;
int ruby_vm_destruct(ruby_vm_t *vm);
void ruby_vm_at_exit(void (*func)(ruby_vm_t *));
#ifdef __cplusplus
}
#endif
#endif
